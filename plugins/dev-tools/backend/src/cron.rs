//! What a cron expression says, and when it runs next: as crontab, Spring and Quartz read it.

use std::collections::BTreeSet;

use devforge_base::{Error, Result};
use jiff::ZonedDateTime;
use jiff::civil::{Date, Time, Weekday};
use serde::Deserialize;
use serde_json::{Value, json};

/// How many runs are told.
const RUNS: usize = 10;
/// How far ahead runs are looked for: a 29 February on one day of the week can take 40 years.
const DAYS_AHEAD: usize = 366 * 41;

const MONTHS: [&str; 12] = [
    "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
];
const WEEKDAYS: [&str; 7] = ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Dialect {
    /// Five fields; a day fits when either of its two fields does.
    Unix,
    /// Six fields, seconds first.
    Spring,
    /// Six or seven fields; Sunday is 1, and one of the two day fields is `?`.
    Quartz,
}

/// A day of the month that depends on the month.
#[derive(Debug, PartialEq, Eq)]
enum MonthDay {
    /// So many days before the last.
    BeforeLast(i8),
    LastWorkday,
    /// The workday nearest to a day, in the same month.
    Workday(i8),
}

/// A day of the week that is one of the month's; Sunday is 0.
#[derive(Debug, PartialEq, Eq)]
enum WeekDay {
    Last(i8),
    Nth(i8, i8),
}

#[derive(Debug, Default)]
struct Expression {
    seconds: BTreeSet<i16>,
    minutes: BTreeSet<i16>,
    hours: BTreeSet<i16>,
    days: BTreeSet<i16>,
    month_days: Vec<MonthDay>,
    months: BTreeSet<i16>,
    weekdays: BTreeSet<i16>,
    week_days: Vec<WeekDay>,
    /// Every year when empty.
    years: BTreeSet<i16>,
    /// A day fits when either field does, not both.
    either: bool,
}

/// The numbers a field takes.
struct Kind {
    id: &'static str,
    min: i16,
    max: i16,
    names: &'static [&'static str],
}

const fn kind(id: &'static str, min: i16, max: i16) -> Kind {
    Kind {
        id,
        min,
        max,
        names: &[],
    }
}

fn kinds(dialect: Dialect, count: usize) -> Vec<Kind> {
    let weekday = if dialect == Dialect::Quartz {
        (1, 7)
    } else {
        (0, 7)
    };
    let mut kinds = vec![
        kind("minute", 0, 59),
        kind("hour", 0, 23),
        kind("day", 1, 31),
        Kind {
            names: &MONTHS,
            ..kind("month", 1, 12)
        },
        Kind {
            names: &WEEKDAYS,
            ..kind("weekday", weekday.0, weekday.1)
        },
    ];
    if dialect != Dialect::Unix {
        kinds.insert(0, kind("second", 0, 59));
    }
    if count == 7 {
        kinds.push(kind("year", 1970, 2099));
    }
    kinds
}

fn number(text: &str, kind: &Kind) -> Option<i16> {
    if let Some(at) = kind
        .names
        .iter()
        .position(|name| name.eq_ignore_ascii_case(text))
    {
        // Months count from 1; Sunday is 0 or, in Quartz, 1.
        return Some(i16::try_from(at).ok()? + kind.min);
    }
    let digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    text.parse()
        .ok()
        .filter(|n| digits && (kind.min..=kind.max).contains(n))
}

/// The numbers one part of a list stands for: `*`, `5`, `1-5`, any of them with `/2`.
fn numbers(part: &str, kind: &Kind, dialect: Dialect) -> Option<Vec<i16>> {
    let (range, step) = match part.split_once('/') {
        Some((range, step)) => (range, Some(step.parse::<usize>().ok().filter(|s| *s > 0)?)),
        None => (part, None),
    };
    // 0 and 7 are both Sunday.
    let top = if kind.id == "weekday" && kind.min == 0 {
        6
    } else {
        kind.max
    };
    let all: Vec<i16> = if range == "*" {
        (kind.min..=top).collect()
    } else if let Some((from, to)) = range.split_once('-') {
        let (from, to) = (number(from, kind)?, number(to, kind)?);
        match dialect {
            _ if from <= to => (from..=to).collect(),
            Dialect::Quartz if kind.id != "year" => (from..=top).chain(kind.min..=to).collect(),
            _ => return None,
        }
    } else {
        let from = number(range, kind)?;
        match step {
            None => vec![from],
            // Crontab steps through a range only.
            Some(_) if dialect == Dialect::Unix => return None,
            Some(_) => (from..=top.max(from)).collect(),
        }
    };
    Some(all.into_iter().step_by(step.unwrap_or(1)).collect())
}

fn month_day(part: &str, kind: &Kind) -> Option<MonthDay> {
    let small = |n: i16| i8::try_from(n).ok();
    match part {
        "L" => Some(MonthDay::BeforeLast(0)),
        "LW" | "WL" => Some(MonthDay::LastWorkday),
        _ => match (part.strip_prefix("L-"), part.strip_suffix('W')) {
            (Some(before), _) => Some(MonthDay::BeforeLast(
                before.parse().ok().filter(|n| (1..=30).contains(n))?,
            )),
            (_, Some(day)) => Some(MonthDay::Workday(small(number(day, kind)?)?)),
            _ => None,
        },
    }
}

/// Sunday as 0, whatever `kind` calls it.
fn from_sunday(n: i16, kind: &Kind) -> i16 {
    (n - kind.min) % 7
}

fn week_day(part: &str, kind: &Kind) -> Option<WeekDay> {
    let day = |text: &str| i8::try_from(from_sunday(number(text, kind)?, kind)).ok();
    if let Some((text, nth)) = part.split_once('#') {
        let nth = nth.parse().ok().filter(|n| (1..=5).contains(n))?;
        return Some(WeekDay::Nth(day(text)?, nth));
    }
    Some(WeekDay::Last(day(part.strip_suffix('L')?)?))
}

fn macros(text: &str) -> Option<&'static str> {
    Some(match text {
        "@yearly" | "@annually" => "0 0 1 1 *",
        "@monthly" => "0 0 1 * *",
        "@weekly" => "0 0 * * 0",
        "@daily" | "@midnight" => "0 0 * * *",
        "@hourly" => "0 * * * *",
        _ => return None,
    })
}

/// Reads `text`, and what each of its fields says for the window.
fn read(text: &str, dialect: Dialect) -> Result<(Expression, Vec<Value>)> {
    let known = macros(text).filter(|_| dialect != Dialect::Quartz);
    let text = match known {
        Some(known) if dialect == Dialect::Spring => format!("0 {known}"),
        Some(known) => known.to_string(),
        None => text.to_string(),
    };
    let fields: Vec<String> = text.split_whitespace().map(str::to_uppercase).collect();
    let (least, most) = match dialect {
        Dialect::Unix => (5, 5),
        Dialect::Spring => (6, 6),
        Dialect::Quartz => (6, 7),
    };
    if !(least..=most).contains(&fields.len()) {
        return Err(Error::new("tools.cron-count")
            .with("least", least.to_string())
            .with("most", most.to_string())
            .with("found", fields.len().to_string()));
    }
    let mut read = Expression::default();
    if dialect == Dialect::Unix {
        read.seconds.insert(0);
    }
    let mut told = Vec::new();
    let mut day_fields = (String::new(), String::new());
    for (at, (field, kind)) in fields.iter().zip(kinds(dialect, fields.len())).enumerate() {
        let wrong = || {
            Error::new("tools.cron-field")
                .with("at", (at + 1).to_string())
                .with("text", field.clone())
        };
        let is_day = matches!(kind.id, "day" | "weekday");
        let mut set = BTreeSet::new();
        let mut special = false;
        for part in field.split(',') {
            let whole = if part == "?" && field == "?" && is_day && dialect != Dialect::Unix {
                "*"
            } else {
                part
            };
            // The last day of a week, alone.
            let whole = if whole == "L" && kind.id == "weekday" && dialect != Dialect::Unix {
                "SAT"
            } else {
                whole
            };
            if let Some(found) = numbers(whole, &kind, dialect) {
                set.extend(found);
            } else if !is_day || dialect == Dialect::Unix {
                return Err(wrong());
            } else if kind.id == "day" {
                read.month_days
                    .push(month_day(whole, &kind).ok_or_else(wrong)?);
                special = true;
            } else {
                read.week_days
                    .push(week_day(whole, &kind).ok_or_else(wrong)?);
                special = true;
            }
        }
        if kind.id == "weekday" {
            set = set.into_iter().map(|n| from_sunday(n, &kind)).collect();
        }
        let full = match kind.id {
            "weekday" => 7,
            _ => usize::try_from(kind.max - kind.min + 1).unwrap_or(0),
        };
        let every = set.len() == full;
        told.push(json!({
            "id": kind.id,
            "text": field,
            // Days that depend on the month are told as they are written.
            "values": if every || special { None } else { Some(&set) },
            "every": every,
        }));
        match kind.id {
            "second" => read.seconds = set,
            "minute" => read.minutes = set,
            "hour" => read.hours = set,
            "day" => {
                read.days = set;
                day_fields.0.clone_from(field);
            }
            "month" => read.months = set,
            "weekday" => {
                read.weekdays = set;
                day_fields.1.clone_from(field);
            }
            _ if every => {}
            _ => read.years = set,
        }
    }
    if dialect == Dialect::Quartz && (day_fields.0 == "?") == (day_fields.1 == "?") {
        return Err(Error::new("tools.cron-question"));
    }
    read.either = dialect == Dialect::Unix
        && !day_fields.0.starts_with('*')
        && !day_fields.1.starts_with('*');
    Ok((read, told))
}

fn is_workday(date: Date) -> bool {
    !matches!(date.weekday(), Weekday::Saturday | Weekday::Sunday)
}

/// The workday nearest to the `day`th of `date`'s month, without leaving it.
fn near(date: Date, day: i8) -> Option<i8> {
    let last = date.days_in_month();
    let on = date.with().day(day).build().ok()?;
    Some(match on.weekday() {
        Weekday::Saturday if day == 1 => 3,
        Weekday::Saturday => day - 1,
        Weekday::Sunday if day == last => day - 2,
        Weekday::Sunday => day + 1,
        _ => day,
    })
}

impl Expression {
    fn takes(&self, date: Date) -> bool {
        if !self.months.contains(&i16::from(date.month()))
            || !(self.years.is_empty() || self.years.contains(&date.year()))
        {
            return false;
        }
        let (day, last) = (date.day(), date.days_in_month());
        let weekday = date.weekday().to_sunday_zero_offset();
        let of_month = self.days.contains(&i16::from(day))
            || self.month_days.iter().any(|one| match one {
                MonthDay::BeforeLast(before) => day == last - before,
                MonthDay::LastWorkday => {
                    is_workday(date)
                        && (day + 1..=last)
                            .all(|d| date.with().day(d).build().is_ok_and(|d| !is_workday(d)))
                }
                MonthDay::Workday(wanted) => near(date, *wanted) == Some(day),
            });
        let of_week = self.weekdays.contains(&i16::from(weekday))
            || self.week_days.iter().any(|one| match one {
                WeekDay::Last(wanted) => weekday == *wanted && day + 7 > last,
                WeekDay::Nth(wanted, nth) => weekday == *wanted && (day - 1) / 7 + 1 == *nth,
            });
        if self.either {
            of_month || of_week
        } else {
            of_month && of_week
        }
    }

    /// The first `count` runs after `now`, in its time zone.
    fn next(&self, now: &ZonedDateTime, count: usize) -> Vec<ZonedDateTime> {
        let mut found: Vec<ZonedDateTime> = Vec::new();
        let small = |n: &i16| i8::try_from(*n).ok();
        for date in now
            .date()
            .series(jiff::Span::new().days(1))
            .take(DAYS_AHEAD)
        {
            if !self.takes(date) {
                continue;
            }
            for hour in self.hours.iter().filter_map(small) {
                for minute in self.minutes.iter().filter_map(small) {
                    for second in self.seconds.iter().filter_map(small) {
                        let Ok(time) = Time::new(hour, minute, second, 0) else {
                            continue;
                        };
                        let Ok(at) = date
                            .to_datetime(time)
                            .to_zoned_datetime(now.time_zone().clone())
                        else {
                            continue;
                        };
                        // An hour the clocks skip lands on the one after it.
                        if at <= *found.last().unwrap_or(now) {
                            continue;
                        }
                        found.push(at);
                        if found.len() == count {
                            return found;
                        }
                    }
                }
            }
        }
        found
    }
}

/// `{fields: [{id, text, values, every}], either, next}` of `text`, as `dialect` reads it.
pub fn explained(text: &str, dialect: Dialect, now: &ZonedDateTime) -> Result<Value> {
    let (read, fields) = read(text.trim(), dialect)?;
    let next: Vec<Value> = read
        .next(now, RUNS)
        .iter()
        .map(|at| {
            json!({
                "at": at.strftime("%Y-%m-%d %H:%M:%S").to_string(),
                "weekday": at.weekday().to_sunday_zero_offset(),
            })
        })
        .collect();
    Ok(json!({ "fields": fields, "either": read.either, "next": next }))
}

#[cfg(test)]
#[path = "cron_test.rs"]
mod tests;
