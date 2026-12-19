//! Euro amounts as typed and as shown. Cents are integers everywhere; no floats.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoneyError {
    Empty,
    Invalid,
}

/// P9: text to cents. `,` and `.` both separate the cents; at most two decimals.
///
/// `"6.5"` and `"6,50"` are 650; `""`, `"-1"` and `"1.005"` are errors.
pub fn parse_euros(input: &str) -> Result<i64, MoneyError> {
    let text = input.trim();
    if text.is_empty() {
        return Err(MoneyError::Empty);
    }
    let (euros, cents) = text.split_once([',', '.']).unwrap_or((text, ""));
    let all_digits = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
    // Seven digits of euros is far above any entry fee and far below overflow.
    if euros.len() + cents.len() == 0 || euros.len() > 7 || cents.len() > 2 || !all_digits(euros) || !all_digits(cents) {
        return Err(MoneyError::Invalid);
    }
    let number = |part: &str| part.parse::<i64>().unwrap_or(0);
    let cents = if cents.len() == 1 { number(cents) * 10 } else { number(cents) };
    Ok(number(euros) * 100 + cents)
}

/// Cents as text with a decimal comma: `650` is `"6,50"`.
pub fn format_euros(cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    format!("{sign}{},{:02}", cents.abs() / 100, cents.abs() % 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vector_20_parse_euros() {
        assert_eq!(parse_euros("6.5"), Ok(650));
        assert_eq!(parse_euros("6,50"), Ok(650));
        assert_eq!(parse_euros("0.07"), Ok(7));
        assert_eq!(parse_euros(""), Err(MoneyError::Empty));
        assert_eq!(parse_euros("1.005"), Err(MoneyError::Invalid));
        assert_eq!(parse_euros("-1"), Err(MoneyError::Invalid));
    }

    #[test]
    fn parse_euros_edges() {
        assert_eq!(parse_euros(" 12 "), Ok(1200));
        assert_eq!(parse_euros("12,"), Ok(1200));
        assert_eq!(parse_euros(",5"), Ok(50));
        assert_eq!(parse_euros("0"), Ok(0));
        for bad in [",", "1,2,3", "1 2", "1e2", "12345678", "٣"] {
            assert_eq!(parse_euros(bad), Err(MoneyError::Invalid), "{bad}");
        }
    }

    #[test]
    fn format_and_parse_agree() {
        for cents in [0, 7, 50, 650, 1200, 123_456] {
            assert_eq!(parse_euros(&format_euros(cents)), Ok(cents));
        }
        assert_eq!(format_euros(650), "6,50");
        assert_eq!(format_euros(7), "0,07");
    }
}
