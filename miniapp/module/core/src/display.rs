//! Ready-to-show amount strings, computed in the module so QML only displays them.
//!
//! Amounts stay exact u128 integers on the wire (`"claimable": "94138000"`) and are also
//! returned formatted with the token's decimals (`"claimable_display": "94,138,000 LEZ"`).
//! Native LEZ is whole units (0 decimals) by default; the network profile's `native_decimals`
//! or the `decimals` setting overrides it.

use std::sync::atomic::{AtomicU8, Ordering};

static DECIMALS: AtomicU8 = AtomicU8::new(0);
const SYMBOL: &str = "LEZ";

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

/// Format a native LEZ base-unit amount with `decimals` fractional places.
/// "1000" (0 decimals) -> "1,000 LEZ"; "94138000" (9 decimals) -> "0.094138 LEZ".
pub fn amount_with_decimals(value: u128, decimals: u8) -> String {
    let decimals = decimals.min(18) as usize;
    if decimals == 0 {
        return format!("{} {SYMBOL}", group(&value.to_string()));
    }
    let base = 10u128.pow(decimals as u32);
    let whole = value / base;
    let fraction = value % base;
    let mut out = group(&whole.to_string());
    if fraction > 0 {
        let mut digits = fraction.to_string();
        while digits.len() < decimals {
            digits.insert(0, '0');
        }
        let trimmed = digits.trim_end_matches('0');
        out.push('.');
        out.push_str(trimmed);
    }
    out.push(' ');
    out.push_str(SYMBOL);
    out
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

/// An amount of a schedule's token: native LEZ (the zero token) as `amount`; another token's
/// base units grouped, using its name when known (never "LEZ") or "units" otherwise.
pub fn amount_of_named(value: u128, token: &[u8; 32], token_name: Option<&str>) -> String {
    if *token == [0u8; 32] {
        return amount(value);
    }
    match token_name.and_then(clean_token_name) {
        Some(name) if !name.eq_ignore_ascii_case(SYMBOL) => {
            format!("{} {name}", group(&value.to_string()))
        }
        _ => format!("{} units", group(&value.to_string())),
    }
}

/// An amount of a schedule's token: native LEZ (the zero token) as `amount`; another token's
/// base units grouped, as "1,000,000 units" (its decimals and symbol aren't known here).
pub fn amount_of(value: u128, token: &[u8; 32]) -> String {
    amount_of_named(value, token, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_whole_lez_decimals_and_tokens() {
        assert_eq!(amount_with_decimals(0, 0), "0 LEZ");
        assert_eq!(amount_with_decimals(1_600_675, 0), "1,600,675 LEZ");
        assert_eq!(amount_with_decimals(1_000, 2), "10 LEZ");
        assert_eq!(amount_with_decimals(94_138_000, 9), "0.094138 LEZ");
        assert_eq!(amount_with_decimals(1_000_000_000, 9), "1 LEZ");
        assert_eq!(amount_of(1_000_000, &[7u8; 32]), "1,000,000 units");
        assert_eq!(
            amount_of_named(1_000_000, &[7u8; 32], Some("Acme")),
            "1,000,000 Acme"
        );
        assert_eq!(
            amount_of_named(1_000_000, &[7u8; 32], Some("LEZ")),
            "1,000,000 units"
        );
        assert_eq!(clean_token_name("  \u{202e}Acme\x07 "), Some("Acme".into()));
        assert_eq!(clean_token_name("   "), None);
    }
}
