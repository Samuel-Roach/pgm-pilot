//! What each kind of field accepts. A field whose text fails its check
//! isn't saved: it shakes and shows red instead (see `LineInput::validate`).

use std::rc::Rc;

use pgm_xml::schema::Kind;

pub type Check = Rc<dyn Fn(&str) -> bool>;

/// A number, or PGM's `oo` / `-oo` for unbounded.
pub fn number(s: &str) -> bool {
    let s = s.trim();
    matches!(s, "oo" | "-oo" | "+oo") || s.parse::<f64>().is_ok_and(|v| v.is_finite())
}

/// A whole number from `min` to `max`.
pub fn whole_in(s: &str, min: i64, max: i64) -> bool {
    s.trim().parse::<i64>().is_ok_and(|v| (min..=max).contains(&v))
}

/// A duration: `30s`, `5m`, `1h30m`, `2.5m`, `20t` (ticks), a bare number
/// of seconds, `oo`, or ISO-8601 such as `PT1M30S`.
pub fn duration(s: &str) -> bool {
    let s = s.trim().to_ascii_lowercase();
    if matches!(s.as_str(), "oo" | "-oo" | "+oo") || number(&s) {
        return true;
    }
    let body = s.strip_prefix("pt").or_else(|| s.strip_prefix('p')).unwrap_or(&s);
    if body.is_empty() {
        return false;
    }
    let mut num = String::new();
    let mut parts = 0;
    let mut chars = body.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() || c == '.' {
            num.push(c);
            continue;
        }
        // A unit closes a number: d, h, m, s, ms or t.
        let unit_ok = matches!(c, 'd' | 'h' | 's' | 't') || (c == 'm' && { if chars.peek() == Some(&'s') { chars.next(); } true });
        if !unit_ok || num.parse::<f64>().is_err() {
            return false;
        }
        num.clear();
        parts += 1;
    }
    num.is_empty() && parts > 0
}

/// `x,y,z`: three numbers.
pub fn vector(s: &str) -> bool {
    let parts: Vec<&str> = s.split(',').collect();
    parts.len() == 3 && parts.iter().all(|p| number(p))
}

/// `x, z`: two numbers, by commas or spaces.
pub fn xz(s: &str) -> bool {
    let parts: Vec<&str> = s.split(|c: char| c == ',' || c.is_whitespace()).filter(|p| !p.is_empty()).collect();
    parts.len() == 2 && parts.iter().all(|p| number(p))
}

/// An id: one word, nothing XML would need escaped.
pub fn id(s: &str) -> bool {
    let s = s.trim();
    !s.is_empty() && !s.chars().any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '&' | ','))
}

/// A Minecraft username: 3 to 16 letters, digits or underscores.
pub fn username(s: &str) -> bool {
    let s = s.trim();
    (3..=16).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// A map version: `1`, `1.2` or `1.2.3`.
pub fn version(s: &str) -> bool {
    let parts: Vec<&str> = s.trim().split('.').collect();
    parts.len() <= 3 && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
}

/// A percentage, `50%`, or a share, `0.5`.
pub fn share(s: &str) -> bool {
    let s = s.trim();
    match s.strip_suffix('%') {
        Some(n) => n.trim().parse::<f64>().is_ok_and(|v| (0. ..=100.).contains(&v)),
        None => s.parse::<f64>().is_ok_and(|v| (0. ..=1.).contains(&v)),
    }
}

/// The check for a field, from its kind and name.
pub fn for_field(kind: Kind, name: &str) -> Option<Check> {
    let f: fn(&str) -> bool = match (kind, name) {
        (_, "id") => id,
        (_, "completion") => share,
        (Kind::Number, _) => number,
        (Kind::Duration, _) => duration,
        (Kind::Vector, _) => vector,
        _ => return None,
    };
    Some(Rc::new(f))
}

/// Whether a field holds a short value (a number or duration) that takes a
/// compact box rather than the full width.
pub fn is_compact(kind: Kind, name: &str) -> bool {
    matches!(kind, Kind::Number | Kind::Duration) || name == "completion"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_durations() {
        assert!(number("-12.5") && number("oo") && !number("ten") && !number("1,2"));
        for ok in ["30s", "5m", "1h30m", "2.5m", "20t", "10", "oo", "PT1M30S", "500ms", "1d"] {
            assert!(duration(ok), "{ok}");
        }
        for bad in ["", "s", "5x", "m5", "1h30", "soon"] {
            assert!(!duration(bad), "{bad}");
        }
    }

    #[test]
    fn shapes_of_text() {
        assert!(vector("0,1,0") && vector("1.5, -2, oo") && !vector("1,2"));
        assert!(xz("10, -4") && xz("10 -4") && !xz("10"));
        assert!(id("red-team") && !id("red team") && !id(""));
        assert!(username("Notch") && username("a_b_c") && !username("no") && !username("has space"));
        assert!(version("1.0.7") && version("2") && !version("1.0.7.1") && !version("v1"));
        assert!(share("100%") && share("0.5") && !share("150%") && !share("half"));
        assert!(whole_in("64", 1, 64) && !whole_in("65", 1, 64) && !whole_in("2.5", 1, 64));
    }
}
