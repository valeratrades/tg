use std::io::Write as _;

use eyre::{Result, bail, ensure, eyre};
use jiff::civil::{Date, DateTime, Time};
use v_utils::{Timeframe, io::file_open::open};

use crate::{
	config::LiveSettings,
	last::{RawMessage, confirm_large_output, format_message_groups, group_consecutive, load_all_messages},
};

pub async fn run(datetime: Option<String>, back: Option<Timeframe>, config: &LiveSettings) -> Result<()> {
	let scope = match (datetime, back) {
		(Some(_), Some(_)) => bail!("Cannot specify both a datetime and --back"),
		(None, None) => bail!("Must specify either a datetime or --back"),
		(None, Some(tf)) => Scope::back(tf)?,
		(Some(dt_str), None) => Scope {
			from: parse_partial_date(&dt_str, utc_now().date())?.to_datetime(Time::midnight()),
			to: DateTime::MAX,
		},
	};

	let messages = scope.messages();

	if !confirm_large_output(messages.len(), config)? {
		return Ok(());
	}

	print!("{}", format_message_groups(&group_consecutive(&messages)));

	Ok(())
}

pub async fn open_scope(scope: Scope) -> Result<()> {
	let messages = scope.messages();
	ensure!(!messages.is_empty(), "No messages between {} and {} UTC", scope.from, scope.to);

	let mut file = tempfile::Builder::new().prefix("tg_scope_").suffix(".md").tempfile()?;
	file.write_all(format_message_groups(&group_consecutive(&messages)).as_bytes())?;
	let mut permissions = file.as_file().metadata()?.permissions();
	permissions.set_readonly(true); // edits here are not synced back to Telegram
	file.as_file().set_permissions(permissions)?;

	open(file.path()).await?;
	Ok(())
}

/// Inclusive UTC time range
#[derive(Clone, Copy, Debug)]
pub struct Scope {
	from: DateTime,
	to: DateTime,
}
impl Scope {
	fn back(tf: Timeframe) -> Result<Self> {
		Ok(Self {
			from: utc_now().checked_sub(jiff::SignedDuration::try_from(tf.duration())?)?,
			to: DateTime::MAX,
		})
	}

	fn messages(&self) -> Vec<RawMessage> {
		let mut messages = load_all_messages();
		messages.retain(|m| match m.time {
			Some(t) => (self.from..=self.to).contains(&m.date.to_datetime(t)),
			None => (self.from.date()..=self.to.date()).contains(&m.date), // legacy messages carry no time-of-day
		});
		messages.sort_by(|a, b| a.date.cmp(&b.date).then_with(|| a.message_id.cmp(&b.message_id)));
		messages
	}
}
impl std::str::FromStr for Scope {
	type Err = eyre::Report;

	fn from_str(s: &str) -> Result<Self> {
		if !s.contains(':') {
			return Self::back(s.parse()?);
		}
		let today = utc_now().date();
		let bound = |s: &str, bare_date_time: Time| -> Result<DateTime> {
			match s.contains('T') {
				true => Ok(s.parse()?),
				false => Ok(parse_partial_date(s, today)?.to_datetime(bare_date_time)),
			}
		};
		// times contain `:` too, so the separator is whichever one has a valid bound on both sides
		let (from, to) = s
			.match_indices(':')
			.find_map(|(i, _)| Some((bound(&s[..i], Time::midnight()).ok()?, bound(&s[i + 1..], Time::MAX).ok()?)))
			.ok_or_else(|| eyre!("Invalid range '{s}'. Expected <from>:<to>, each YYYY-MM-DD, MM-DD, DD, or YYYY-MM-DDTHH:MM"))?;
		ensure!(from <= to, "Range starts after it ends: {from} > {to}");
		Ok(Self { from, to })
	}
}

fn utc_now() -> DateTime {
	jiff::Timestamp::now().to_zoned(jiff::tz::TimeZone::UTC).datetime()
}

/// Parse a partial date string, filling missing components from `now`.
/// Supported formats: "YYYY-MM-DD", "MM-DD", "DD"
/// Also accepts `/` as separator.
fn parse_partial_date(s: &str, today: Date) -> Result<Date> {
	let s = s.replace('/', "-");
	let parts: Vec<&str> = s.split('-').collect();
	match parts.len() {
		3 => {
			let year: i16 = parts[0].parse()?;
			let month: i8 = parts[1].parse()?;
			let day: i8 = parts[2].parse()?;
			Ok(Date::new(year, month, day)?)
		}
		2 => {
			let month: i8 = parts[0].parse()?;
			let day: i8 = parts[1].parse()?;
			let candidate = Date::new(today.year(), month, day)?;
			if candidate > today { Ok(Date::new(today.year() - 1, month, day)?) } else { Ok(candidate) }
		}
		1 => {
			let day: i8 = parts[0].parse()?;
			let candidate = Date::new(today.year(), today.month(), day)?;
			if candidate > today {
				let prev = today.first_of_month().checked_sub(jiff::Span::new().days(1))?;
				Ok(Date::new(prev.year(), prev.month(), day)?)
			} else {
				Ok(candidate)
			}
		}
		_ => bail!("Invalid date format: '{s}'. Expected YYYY-MM-DD, MM-DD, or DD"),
	}
}
