//! Byte limits. `MB` (decimal, 10^6 bytes) and `MiB` (binary, 2^20 bytes) are different units and the difference (4.86 %) is larger than the safety
//! reserve of any rate control, so the unit is part of every user-facing limit and the limit itself is stored ONLY as an integer number of bytes.
//! A limit that is not a whole number of bytes is rounded DOWN (a limit is never exceeded by rounding).

use crate::lang::MsgLang;
use std::fmt;

/// Bytes in one MB (10^6).
pub const MB: u64 = 1_000_000;
/// Bytes in one MiB (2^20).
pub const MIB: u64 = 1_048_576;
/// Smallest limit accepted (64 KiB): below it no container with a picture and a sound track fits, and a typing mistake ("0,5" instead of "50") is caught.
pub const MIN_LIMIT_BYTES: u64 = 64 * 1024;
/// Largest limit accepted (1 TiB): far above any local file; keeps all arithmetic in `u64`/`u128` far from overflow.
pub const MAX_LIMIT_BYTES: u64 = 1 << 40;

/// The unit a person typed or chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeUnit {
    /// 10^6 bytes.
    Mb,
    /// 2^20 bytes.
    Mib,
    /// 10^9 bytes.
    Gb,
    /// 2^30 bytes.
    Gib,
}

impl SizeUnit {
    /// Bytes in one unit.
    #[must_use]
    pub fn bytes(self) -> u64 {
        match self {
            SizeUnit::Mb => MB,
            SizeUnit::Mib => MIB,
            SizeUnit::Gb => 1_000_000_000,
            SizeUnit::Gib => 1 << 30,
        }
    }

    /// Label shown in the interface.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            SizeUnit::Mb => "MB",
            SizeUnit::Mib => "MiB",
            SizeUnit::Gb => "GB",
            SizeUnit::Gib => "GiB",
        }
    }
}

/// Why a limit was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LimitError {
    /// Not a number (or a number with a sign, an exponent, more than one separator ...).
    Syntax(String),
    /// Below [`MIN_LIMIT_BYTES`].
    TooSmall(u64),
    /// Above [`MAX_LIMIT_BYTES`].
    TooLarge,
    /// The text names a unit that does not exist.
    UnknownUnit(String),
}

impl fmt::Display for LimitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LimitError::Syntax(s) => write!(f, "'{s}' is not a size (examples: 25 MB, 12.5 MiB)"),
            LimitError::TooSmall(b) => write!(
                f,
                "a limit of {b} bytes is too small for any video (minimum {MIN_LIMIT_BYTES} bytes)"
            ),
            LimitError::TooLarge => f.write_str("the limit is larger than 1 TiB"),
            LimitError::UnknownUnit(u) => write!(f, "unknown unit '{u}' (use MB, MiB, GB or GiB)"),
        }
    }
}

impl LimitError {
    /// The message in the language the caller names (`Display` is the English one).
    #[must_use]
    pub fn text(&self, lang: MsgLang) -> String {
        if lang == MsgLang::En {
            return self.to_string();
        }
        match self {
            LimitError::Syntax(s) => {
                format!("„{s}” to nie jest rozmiar (przykłady: 25 MB, 12.5 MiB)")
            }
            LimitError::TooSmall(b) => format!(
                "limit {b} bajtów jest za mały dla jakiegokolwiek filmu (minimum {MIN_LIMIT_BYTES} bajtów)"
            ),
            LimitError::TooLarge => "limit jest większy niż 1 TiB".to_string(),
            LimitError::UnknownUnit(u) => {
                format!("nieznana jednostka „{u}” (użyj MB, MiB, GB lub GiB)")
            }
        }
    }
}

/// A hard upper bound on the size of an output file, in whole bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ByteLimit(u64);

impl ByteLimit {
    /// A limit of exactly `bytes`.
    pub fn from_bytes(bytes: u64) -> Result<Self, LimitError> {
        if bytes < MIN_LIMIT_BYTES {
            return Err(LimitError::TooSmall(bytes));
        }
        if bytes > MAX_LIMIT_BYTES {
            return Err(LimitError::TooLarge);
        }
        Ok(ByteLimit(bytes))
    }

    /// `whole` + `frac_digits` (decimal digits after the separator) in `unit`, exact integer arithmetic, rounded down.
    pub fn from_decimal(whole: u64, frac_digits: &str, unit: SizeUnit) -> Result<Self, LimitError> {
        if frac_digits.len() > 18 || !frac_digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(LimitError::Syntax(format!("{whole}.{frac_digits}")));
        }
        let unit_bytes = u128::from(unit.bytes());
        let mut total = u128::from(whole) * unit_bytes;
        if !frac_digits.is_empty() {
            let frac: u128 = frac_digits
                .parse()
                .map_err(|_| LimitError::Syntax(frac_digits.to_string()))?;
            let scale = 10u128.pow(u32::try_from(frac_digits.len()).unwrap_or(18));
            total += frac * unit_bytes / scale; // floor
        }
        let total = u64::try_from(total).map_err(|_| LimitError::TooLarge)?;
        ByteLimit::from_bytes(total)
    }

    /// Parses text such as `25 MB`, `25MB`, `12,5 MiB`, `0.5 GiB`; a bare number is NOT accepted (the unit is part of the limit).
    pub fn parse(text: &str) -> Result<Self, LimitError> {
        let t = text.trim();
        let split = t
            .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ','))
            .ok_or_else(|| LimitError::Syntax(t.to_string()))?;
        let (num, unit) = t.split_at(split);
        let unit = unit.trim();
        let unit = match unit.to_ascii_lowercase().as_str() {
            "mb" => SizeUnit::Mb,
            "mib" => SizeUnit::Mib,
            "gb" => SizeUnit::Gb,
            "gib" => SizeUnit::Gib,
            other => return Err(LimitError::UnknownUnit(other.to_string())),
        };
        if num.is_empty() || num.matches(['.', ',']).count() > 1 {
            return Err(LimitError::Syntax(t.to_string()));
        }
        let (whole, frac) = match num.split_once(['.', ',']) {
            Some((w, f)) => (w, f),
            None => (num, ""),
        };
        let whole: u64 = if whole.is_empty() {
            0
        } else {
            whole
                .parse()
                .map_err(|_| LimitError::Syntax(t.to_string()))?
        };
        ByteLimit::from_decimal(whole, frac, unit)
    }

    /// The limit in bytes.
    #[must_use]
    pub fn bytes(self) -> u64 {
        self.0
    }

    /// Text for the interface that shows BOTH units, so that nobody has to guess which one is meant.
    #[must_use]
    pub fn describe(self) -> String {
        self.describe_in(MsgLang::Pl)
    }

    /// [`ByteLimit::describe`] in the language the caller names.
    #[must_use]
    pub fn describe_in(self, lang: MsgLang) -> String {
        let bytes = match lang {
            MsgLang::Pl => "bajtów",
            MsgLang::En => "bytes",
        };
        format!(
            "{} {bytes} ({:.2} MB = {:.2} MiB)",
            self.0,
            self.0 as f64 / MB as f64,
            self.0 as f64 / MIB as f64
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mb_and_mib_are_different_units() {
        let mb = ByteLimit::parse("25 MB").unwrap_or_else(|_| unreachable!());
        let mib = ByteLimit::parse("25 MiB").unwrap_or_else(|_| unreachable!());
        assert_eq!(mb.bytes(), 25_000_000);
        assert_eq!(mib.bytes(), 26_214_400);
        assert!(mib > mb);
    }

    #[test]
    fn the_reference_limits_of_the_task() {
        for (t, b) in [
            ("10 MB", 10_000_000u64),
            ("25MB", 25_000_000),
            ("50 mb", 50_000_000),
            ("100 MB", 100_000_000),
            ("10 MiB", 10_485_760),
            ("100 MiB", 104_857_600),
        ] {
            assert_eq!(ByteLimit::parse(t).map(ByteLimit::bytes), Ok(b), "{t}");
        }
    }

    #[test]
    fn decimals_are_exact_and_rounded_down_never_up() {
        // 12.5 MB = 12_500_000 exactly (a float would also get this one right; the next ones are where floats lie)
        assert_eq!(
            ByteLimit::parse("12,5 MB").map(ByteLimit::bytes),
            Ok(12_500_000)
        );
        assert_eq!(
            ByteLimit::parse("12.5 MB").map(ByteLimit::bytes),
            Ok(12_500_000)
        );
        // 0.1 MiB = 104857.6 bytes -> 104857 (down)
        assert_eq!(
            ByteLimit::parse("0.1 MiB").map(ByteLimit::bytes),
            Ok(104_857)
        );
        // 33.3333333 MB: down, not to the nearest
        assert_eq!(
            ByteLimit::parse("33.3333339 MB").map(ByteLimit::bytes),
            Ok(33_333_333)
        );
        assert_eq!(
            ByteLimit::parse("1.5 GiB").map(ByteLimit::bytes),
            Ok(1_610_612_736)
        );
    }

    #[test]
    fn nonsense_is_refused_not_guessed() {
        for t in [
            "", "MB", "25", "25 KB", "-5 MB", "2e3 MB", "1.2.3 MB", "1,2,3 MB", "25 M B", "abc",
        ] {
            assert!(ByteLimit::parse(t).is_err(), "{t:?} must be refused");
        }
        assert_eq!(ByteLimit::parse("25"), Err(LimitError::Syntax("25".into())));
        assert!(matches!(
            ByteLimit::parse("25 KB"),
            Err(LimitError::UnknownUnit(_))
        ));
    }

    #[test]
    fn absurd_limits_are_refused() {
        assert!(matches!(
            ByteLimit::from_bytes(0),
            Err(LimitError::TooSmall(0))
        ));
        assert!(matches!(
            ByteLimit::parse("0.01 MB"),
            Err(LimitError::TooSmall(_))
        ));
        assert_eq!(ByteLimit::parse("2000 GiB"), Err(LimitError::TooLarge));
        assert_eq!(
            ByteLimit::parse("99999999999999999999 MB"),
            Err(LimitError::Syntax("99999999999999999999 MB".into()))
        );
    }

    #[test]
    fn describe_shows_both_units() {
        let s = ByteLimit::from_bytes(25_000_000)
            .map(ByteLimit::describe)
            .unwrap_or_default();
        assert!(
            s.contains("25000000 bajtów") && s.contains("25.00 MB") && s.contains("23.84 MiB"),
            "{s}"
        );
    }
}
