//! (0.14.0) A result with a time column, as a line chart (Grafana and InfluxDB's Data Explorer are the precedents):
//! which column is time, which columns are numbers, the points in time order, a time range, and downsampling so a
//! chart never draws more points than it has pixels for. No window here: ui/dbchart.rs draws what this gives.
use super::driver::Rows;

/// A time range: everything, the last N seconds (before the newest point for a result; "now" for a query), or between
/// two moments (unix ms).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Range { #[default] All, Last(i64), Between(i64, i64) }
impl Range {
    pub fn label(&self) -> String {
        match self { Range::All => "All".into(), Range::Last(3600) => "Last hour".into(), Range::Last(86400) => "Last 24 h".into(), Range::Last(604800) => "Last 7 days".into(),
            Range::Last(s) => format!("Last {}", if s % 86400 == 0 { format!("{} days", s / 86400) } else if s % 3600 == 0 { format!("{} h", s / 3600) } else { format!("{} min", s / 60) }),
            Range::Between(a, b) => format!("{} – {}", iso(*a), iso(*b)) }
    }
}

/// The chart a result makes: its time column, its number columns, and the points (time in unix ms, a value per
/// number column), sorted by time.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Chart { pub time_col: usize, pub series: Vec<usize>, pub points: Vec<(i64, Vec<Option<f64>>)> }

/// A moment as unix ms: RFC 3339 / ISO 8601 ("2026-12-18T10:00:00Z", "+01:00" offsets, fractions), SQL's
/// "2026-12-18 10:00:00[.fff]" (read as UTC), a date alone, or an epoch number (s, ms, µs or ns by its size).
pub fn parse_time(s: &str) -> Option<i64> {
    let s = s.trim();
    if s.is_empty() { return None }
    if s.chars().all(|c| c.is_ascii_digit() || c == '-') && !s.contains('-') || (s.starts_with('-') && s[1..].chars().all(|c| c.is_ascii_digit())) {
        let n: i64 = s.parse().ok()?;
        let a = n.unsigned_abs() as i128;
        return Some(if a < 100_000_000_000 { n * 1000 } else if a < 100_000_000_000_000 { n } else if a < 100_000_000_000_000_000 { n / 1000 } else { n / 1_000_000 })
    }
    let b = s.as_bytes();
    if b.len() < 10 || b[4] != b'-' || b[7] != b'-' { return None }
    let num = |a: usize, l: usize| -> Option<i64> { s.get(a..a + l)?.parse().ok() };
    let (y, mo, d) = (num(0, 4)?, num(5, 2)?, num(8, 2)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) { return None }
    let (mut h, mut mi, mut se, mut ms, mut off) = (0, 0, 0, 0i64, 0i64);
    if b.len() > 10 {
        if !(b[10] == b'T' || b[10] == b' ' || b[10] == b't') { return None }
        h = num(11, 2)?; mi = num(14, 2)?;
        let mut i = 16;
        if b.get(16) == Some(&b':') { se = num(17, 2)?; i = 19; }
        if b.get(i) == Some(&b'.') || b.get(i) == Some(&b',') { let st = i + 1; let mut e = st; while e < b.len() && b[e].is_ascii_digit() { e += 1; } let frac = &s[st..e]; ms = format!("{:0<3}", &frac[..frac.len().min(3)]).parse().unwrap_or(0); i = e; }
        let rest = s[i..].trim();
        if !rest.is_empty() && rest != "Z" && rest != "z" && !rest.eq_ignore_ascii_case("utc") {
            let (sign, r) = match rest.as_bytes()[0] { b'+' => (1, &rest[1..]), b'-' => (-1, &rest[1..]), _ => return None };
            let r = r.replace(':', "");
            let (oh, om) = (r.get(0..2)?.parse::<i64>().ok()?, r.get(2..4).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0));
            off = sign * (oh * 3600 + om * 60);
        }
    }
    // days since 1970-01-01 (civil calendar)
    let (yy, mm) = if mo <= 2 { (y - 1, mo + 9) } else { (y, mo - 3) };
    let era = yy.div_euclid(400); let yoe = yy - era * 400; let doy = (153 * mm + 2) / 5 + d - 1; let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some((days * 86400 + h * 3600 + mi * 60 + se - off) * 1000 + ms)
}
/// Unix ms as "2026-12-18 10:00:00" (UTC).
pub fn iso(ms: i64) -> String {
    let s = ms.div_euclid(1000); let days = s.div_euclid(86400); let sod = s.rem_euclid(86400);
    let z = days + 719468; let era = z.div_euclid(146097); let doe = z - era * 146097; let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400; let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); let mp = (5 * doy + 2) / 153; let d = doy - (153 * mp + 2) / 5 + 1; let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", if m <= 2 { y + 1 } else { y }, m, d, sod / 3600, (sod % 3600) / 60, sod % 60)
}

fn time_like(ty: &str, name: &str) -> bool {
    let t = ty.to_lowercase(); let n = name.to_lowercase();
    t.contains("time") || t.contains("date") || n == "time" || n == "_time" || n == "timestamp" || n == "ts" || n.ends_with("_at") || n == "date"
}

/// The chart of a result, when it has one: a column whose type (or name) says time and whose values read as times,
/// and at least one column of numbers.
pub fn chart(r: &Rows) -> Option<Chart> {
    if r.rows.len() < 2 { return None }
    let sample = |c: usize| r.rows.iter().take(50).filter_map(move |row| row.get(c).cloned().flatten());
    let time_col = (0..r.cols.len()).find(|&c| time_like(&r.cols[c].ty, &r.cols[c].name) && { let v: Vec<String> = sample(c).collect(); !v.is_empty() && v.iter().all(|x| parse_time(x).is_some() && (x.contains('-') || r.cols[c].ty.to_lowercase().contains("time"))) })?;
    let series: Vec<usize> = (0..r.cols.len()).filter(|&c| c != time_col && Some(c) != r.key_col && { let v: Vec<String> = sample(c).collect(); !v.is_empty() && v.iter().all(|x| x.trim().parse::<f64>().is_ok()) }).collect();
    if series.is_empty() { return None }
    let mut points: Vec<(i64, Vec<Option<f64>>)> = r.rows.iter().filter_map(|row| { let t = parse_time(row.get(time_col)?.as_deref()?)?; Some((t, series.iter().map(|&c| row.get(c).cloned().flatten().and_then(|x| x.trim().parse().ok())).collect())) }).collect();
    points.sort_by_key(|p| p.0);
    Some(Chart { time_col, series, points })
}

/// The points inside a range (a relative range counts back from `now`, unix ms).
pub fn within(points: &[(i64, Vec<Option<f64>>)], range: Range, now: i64) -> Vec<(i64, Vec<Option<f64>>)> {
    let (a, b) = match range { Range::All => (i64::MIN, i64::MAX), Range::Last(s) => (now - s * 1000, i64::MAX), Range::Between(a, b) => (a, b) };
    points.iter().filter(|p| p.0 >= a && p.0 <= b).cloned().collect()
}

/// At most `max` points: equal time buckets, each the average of its values (and its first time), so the line keeps its
/// shape; fewer points come back as they are.
pub fn downsample(points: &[(i64, Vec<Option<f64>>)], max: usize) -> Vec<(i64, Vec<Option<f64>>)> {
    if points.len() <= max || max < 2 { return points.to_vec() }
    let (t0, t1) = (points[0].0, points[points.len() - 1].0);
    let width = ((t1 - t0) as f64 / max as f64).max(1.0);
    let n = points[0].1.len();
    let mut out: Vec<(i64, Vec<Option<f64>>)> = vec![];
    let mut cur: Option<(usize, i64, Vec<(f64, u32)>)> = None;
    for (t, vals) in points {
        let b = (((t - t0) as f64 / width) as usize).min(max - 1);
        if cur.as_ref().is_none_or(|c| c.0 != b) {
            if let Some((_, ct, acc)) = cur.take() { out.push((ct, acc.iter().map(|(s, k)| (*k > 0).then(|| s / *k as f64)).collect())); }
            cur = Some((b, *t, vec![(0.0, 0); n]));
        }
        if let Some((_, _, acc)) = cur.as_mut() { for (i, v) in vals.iter().enumerate() { if let Some(v) = v { acc[i].0 += v; acc[i].1 += 1; } } }
    }
    if let Some((_, ct, acc)) = cur.take() { out.push((ct, acc.iter().map(|(s, k)| (*k > 0).then(|| s / *k as f64)).collect())); }
    out
}

/// A relative range in each database's own words, for a table's time column (`col` already quoted): the database's
/// own clock decides "now", so its time zone is the one its times are written in.
pub fn sql_since(e: super::config::Engine, col: &str, secs: i64) -> String {
    use super::config::Engine::*;
    match e {
        Mariadb | Mysql => format!("{col} >= NOW() - INTERVAL {secs} SECOND"),
        Postgres => format!("{col} >= now() - interval '{secs} seconds'"),
        Oracle => format!("{col} >= SYSTIMESTAMP - NUMTODSINTERVAL({secs}, 'SECOND')"),
        Mssql => format!("{col} >= DATEADD(second, -{secs}, SYSDATETIME())"),
        // (review 0.14.0) as times, not as text: ISO text with a T and a Z compares right
        Sqlite => format!("julianday({col}) >= julianday('now', '-{secs} seconds')"),
        Duckdb => format!("{col} >= now() - INTERVAL {secs} SECOND"),
        // InfluxDB: its driver turns $range into its own syntax
        _ => format!("$range({},now)", "-".to_string() + &secs.to_string()),
    }
}
/// Between two moments typed by the person (written as typed: the database reads them in its own time zone).
pub fn sql_between(e: super::config::Engine, col: &str, a: &str, b: &str) -> String {
    use super::config::Engine::*;
    let lit = |s: &str| { let s = s.replace('\'', "''"); if e == Oracle { format!("TIMESTAMP '{s}'") } else { format!("'{s}'") } };
    match e { Influxdb => format!("$range({},{})", parse_time(a).map(|x| x / 1000).unwrap_or(0), parse_time(b).map(|x| (x / 1000).to_string()).unwrap_or("now".into())),
        Sqlite => format!("julianday({col}) BETWEEN julianday({}) AND julianday({})", lit(a), lit(b)),
        _ => format!("{col} >= {} AND {col} <= {}", lit(a), lit(b)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::driver::Col;
    fn rows(cols: &[(&str, &str)], data: &[&[&str]]) -> Rows { Rows { cols: cols.iter().map(|(n, t)| Col { name: n.to_string(), ty: t.to_string() }).collect(), rows: data.iter().map(|r| r.iter().map(|x| if x.is_empty() { None } else { Some(x.to_string()) }).collect()).collect(), ..Default::default() } }

    #[test]
    fn times_are_read_in_every_usual_form() {
        assert_eq!(parse_time("1970-01-01T00:00:01Z"), Some(1000));
        assert_eq!(parse_time("2026-12-18T10:00:00Z"), parse_time("2026-12-18 10:00:00"));
        assert_eq!(parse_time("2026-12-18T11:00:00+01:00"), parse_time("2026-12-18T10:00:00Z"));
        assert_eq!(parse_time("2026-12-18T10:00:00.250Z").unwrap() - parse_time("2026-12-18T10:00:00Z").unwrap(), 250);
        assert_eq!(parse_time("2026-12-18T10:00:00.123456789Z").unwrap() % 1000, 123);
        assert_eq!(parse_time("2026-12-18"), parse_time("2026-12-18 00:00:00"));
        assert_eq!(parse_time("1700000000"), Some(1_700_000_000_000));
        assert_eq!(parse_time("1700000000000"), Some(1_700_000_000_000));
        assert_eq!(parse_time("1700000000000000000"), Some(1_700_000_000_000));
        assert_eq!(parse_time(&i64::MIN.to_string()).is_some(), true, "never overflows");
        assert_eq!(parse_time("hello"), None); assert_eq!(parse_time("2026-13-01"), None);
        assert_eq!(iso(parse_time("2026-02-28T23:59:59Z").unwrap()), "2026-02-28 23:59:59");
        assert_eq!(iso(parse_time("2024-02-29T12:00:00Z").unwrap()), "2024-02-29 12:00:00");
    }

    #[test]
    fn a_result_with_a_time_column_makes_a_chart() {
        let r = rows(&[("time", "timestamp"), ("host", "string"), ("cpu", "double"), ("mem", "bigint")],
            &[&["2026-12-18T10:00:02Z", "a", "0.5", "10"], &["2026-12-18T10:00:00Z", "a", "0.25", ""], &["2026-12-18T10:00:01Z", "b", "1", "12"]]);
        let c = chart(&r).expect("a chart");
        assert_eq!((c.time_col, c.series.clone()), (0, vec![2, 3]));
        assert_eq!(c.points.iter().map(|p| p.0 % 10000).collect::<Vec<_>>(), vec![0, 1000, 2000], "in time order");
        assert_eq!(c.points[0].1, vec![Some(0.25), None]);
        // a SQL datetime column found by its type; a column of text is not a series
        let r = rows(&[("created_at", "datetime"), ("name", "varchar")], &[&["2026-12-18 10:00:00", "x"], &["2026-12-18 11:00:00", "y"]]);
        assert!(chart(&r).is_none(), "no numbers: no chart");
        let r = rows(&[("id", "int"), ("n", "int")], &[&["1", "2"], &["2", "3"]]);
        assert!(chart(&r).is_none(), "no time: no chart");
    }

    #[test]
    fn ranges_and_downsampling() {
        let pts: Vec<(i64, Vec<Option<f64>>)> = (0..10_000).map(|i| (i * 1000, vec![Some(i as f64)])).collect();
        assert_eq!(within(&pts, Range::Last(10), 9_999_000).len(), 11);
        assert_eq!(within(&pts, Range::Between(0, 4_000), 0).len(), 5);
        assert_eq!(within(&pts, Range::All, 0).len(), 10_000);
        let d = downsample(&pts, 500);
        assert!(d.len() <= 500 && d.len() >= 490, "{}", d.len());
        assert_eq!(d[0].1[0], Some(9.5), "each bucket is its average");
        assert!(d.windows(2).all(|w| w[0].0 < w[1].0), "still in time order");
        assert_eq!(downsample(&pts[..10], 500).len(), 10, "few points stay as they are");
        assert_eq!(Range::Last(3600).label(), "Last hour");
        assert!(sql_since(super::super::config::Engine::Postgres, "\"t\"", 3600).contains("interval '3600 seconds'"));
        assert_eq!(sql_since(super::super::config::Engine::Influxdb, "time", 3600), "$range(-3600,now)");
    }
}
