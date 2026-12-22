//! Datas sem dependência: ISO 8601 (UTC) para milissegundos e de volta para `AAAA-MM-DD`.

use std::time::{SystemTime, UNIX_EPOCH};

pub const DAY_MS: i64 = 86_400_000;

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// `2026-11-18T10:06:06.566Z` → ms desde a época. Só o formato que o Claude Code grava.
pub fn parse_iso_ms(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, mo, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (h, mi, se) = (num(11..13)?, num(14..16)?, num(17..19)?);
    let ms = match s.get(19..20) {
        Some(".") => {
            let frac: String = s[20..].chars().take_while(char::is_ascii_digit).collect();
            format!("{frac:0<3}")[..3].parse().ok()?
        }
        _ => 0,
    };
    Some(((days_from_civil(y, mo, d) * 24 + h) * 60 + mi) * 60_000 + se * 1000 + ms)
}

/// ms → `AAAA-MM-DD` no fuso dado em horas.
/// `AAAA-MM-DD HH:MM` no fuso: a hora vai com minuto, nunca segundo.
pub fn minute(ms: i64, tz_hours: i64) -> String {
    let m = (ms + tz_hours * 3_600_000).rem_euclid(DAY_MS) / 60_000;
    format!("{} {:02}:{:02}", date(ms, tz_hours), m / 60, m % 60)
}

/// ms → `2026-11-18T10:06:06.566Z`, o que o `parse_iso_ms` lê.
pub fn iso(ms: i64) -> String {
    let (min, rest) = (minute(ms, 0), ms.rem_euclid(60_000));
    format!(
        "{}:{:02}.{:03}Z",
        min.replace(' ', "T"),
        rest / 1000,
        rest % 1000
    )
}

/// O começo do dia de `ms` no fuso, em ms.
pub fn day_start(ms: i64, tz_hours: i64) -> i64 {
    ms - (ms + tz_hours * 3_600_000).rem_euclid(DAY_MS)
}

pub fn date(ms: i64, tz_hours: i64) -> String {
    let (y, m, d) = civil_from_days((ms + tz_hours * 3_600_000).div_euclid(DAY_MS));
    format!("{y:04}-{m:02}-{d:02}")
}

/// O dia local de `ms` no fuso: dias desde 1970-01-01.
pub fn local_day(ms: i64, tz_hours: i64) -> i64 {
    (ms + tz_hours * 3_600_000).div_euclid(DAY_MS)
}

/// O instante do minuto `min` (desde a meia-noite) do dia local `day`.
pub fn local_at(day: i64, min: i64, tz_hours: i64) -> i64 {
    day * DAY_MS + min * 60_000 - tz_hours * 3_600_000
}

/// O dia da semana do dia local: 0 é domingo (1970-01-01 foi uma quinta).
pub fn weekday(day: i64) -> usize {
    (day + 4).rem_euclid(7) as usize
}

/// `AAAA-MM-DD` → o dia local.
pub fn day_of(s: &str) -> Option<i64> {
    let mut p = s.trim().splitn(3, '-').map(|x| x.parse::<i64>().ok());
    let (y, m, d) = (p.next()??, p.next()??, p.next()??);
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then(|| days_from_civil(y, m, d))
}

// Algoritmos de Howard Hinnant (calendário gregoriano proléptico).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_round_trip() {
        let ms = parse_iso_ms("2026-11-18T10:06:06.566Z").unwrap();
        assert_eq!(ms, 1_794_996_366_566);
        assert_eq!(date(ms, 0), "2026-11-18");
        // 01:30 UTC ainda é o dia anterior em UTC-3.
        let ms = parse_iso_ms("2026-03-01T01:30:00Z").unwrap();
        assert_eq!(date(ms, -3), "2026-02-28");
        assert_eq!(parse_iso_ms("2024-02-29T00:00:00.5Z").unwrap() % 1000, 500);
        assert_eq!(parse_iso_ms("ontem"), None);
    }
}
