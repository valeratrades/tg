use std::{collections::BTreeMap, fmt::Write as _, io::Write as _};

use eyre::Result;
use jiff::civil::Date;

use crate::{
	config::{LiveSettings, TopicsMetadata},
	pull::topic_filepath,
};

pub async fn run(count: usize, config: &LiveSettings) -> Result<()> {
	let mut all_messages = load_all_messages();

	all_messages.sort_by(|a, b| a.date.cmp(&b.date).then_with(|| a.message_id.cmp(&b.message_id)));

	let start = all_messages.len().saturating_sub(count);
	let last_n = &all_messages[start..];

	if !confirm_large_output(last_n.len(), config)? {
		return Ok(());
	}

	print!("{}", format_message_groups(&group_consecutive(last_n)));

	Ok(())
}

/// Prompt for confirmation if message count exceeds the configured threshold.
/// Returns true to proceed, false to abort.
pub(crate) fn confirm_large_output(count: usize, config: &LiveSettings) -> Result<bool> {
	let threshold = config.config()?.print_confirm_threshold;
	if count <= threshold {
		return Ok(true);
	}
	eprint!("{count} messages matched. Continue? [y/N] ");
	std::io::stderr().flush()?;
	let mut input = String::new();
	std::io::stdin().read_line(&mut input)?;
	Ok(input.trim().eq_ignore_ascii_case("y"))
}

pub(crate) struct RawMessage {
	pub message_id: i32,
	pub date: Date,
	/// UTC time-of-day from the message tag, if available.
	pub time: Option<jiff::civil::Time>,
	pub content: String,
	pub is_voice: bool,
	pub group_name: String,
	pub topic_name: String,
}

/// Load all messages from all topic files.
pub(crate) fn load_all_messages() -> Vec<RawMessage> {
	let metadata = TopicsMetadata::load();
	let today = jiff::Timestamp::now().to_zoned(jiff::tz::TimeZone::UTC).date();
	let current_year = today.year();

	let mut all_messages = Vec::new();

	for (group_id, group) in &metadata.groups {
		let group_name = group.name.as_deref().unwrap_or(&format!("group_{group_id}")).to_string();
		let mut group_messages = Vec::new();
		let mut dated = BTreeMap::new();

		for (topic_id, topic_name) in &group.topics {
			let file_path = topic_filepath(*group_id, *topic_id, &metadata);
			let content = match std::fs::read_to_string(&file_path) {
				Ok(c) => c,
				Err(_) => continue,
			};

			let date_map = crate::build_message_date_map(&content, current_year, today);
			for (msg_id, parsed_msg) in crate::sync::parse_file_messages(&content) {
				if let Some(date) = date_map.get(&msg_id) {
					dated.insert(msg_id, (*date, parsed_msg.time));
				}
				group_messages.push((topic_name, msg_id, parsed_msg));
			}
		}

		for (topic_name, msg_id, parsed_msg) in group_messages {
			// messages above a file's first date header take the date of their neighbour by id: ids grow with time across the whole group
			let date = match (dated.range(..=msg_id).next_back(), dated.range(msg_id..).next()) {
				(Some((_, (date, Some(prev)))), _) if parsed_msg.time.is_some_and(|t| t < *prev) => date.tomorrow().expect("message dates are nowhere near the calendar's end"),
				(Some((_, (date, _))), _) | (None, Some((_, (date, _)))) => *date,
				(None, None) => {
					eprintln!("Warning: skipping msg:{msg_id} in {group_name}/{topic_name}: no message in the group has a date");
					continue;
				}
			};
			all_messages.push(RawMessage {
				message_id: msg_id,
				date,
				time: parsed_msg.time,
				content: parsed_msg.content,
				is_voice: parsed_msg.is_voice,
				group_name: group_name.clone(),
				topic_name: topic_name.clone(),
			});
		}
	}

	all_messages
}

/// Group consecutive same-topic messages together.
pub(crate) fn group_consecutive(messages: &[RawMessage]) -> Vec<(&str, &str, Vec<&RawMessage>)> {
	let mut groups: Vec<(&str, &str, Vec<&RawMessage>)> = Vec::new();
	for msg in messages {
		let matches_prev = groups.last().is_some_and(|(g, t, _)| *g == msg.group_name && *t == msg.topic_name);
		if matches_prev {
			groups.last_mut().unwrap().2.push(msg);
		} else {
			groups.push((&msg.group_name, &msg.topic_name, vec![msg]));
		}
	}
	groups
}

pub(crate) fn format_message_groups(groups: &[(&str, &str, Vec<&RawMessage>)]) -> String {
	let mut out = String::new();
	for (i, (group_name, topic_name, messages)) in groups.iter().enumerate() {
		if i > 0 {
			out.push('\n');
		}
		writeln!(out, "## {group_name}/{topic_name}").expect("String writes are infallible");
		for msg in messages {
			let display_content = format_display_content(&msg.content, msg.is_voice);
			let time_str = format_message_time(msg);
			writeln!(out, "[{time_str}] {display_content}").expect("String writes are infallible");
		}
	}
	out
}

fn format_message_time(msg: &RawMessage) -> String {
	match msg.time {
		Some(time) => format!("{} {} UTC", msg.date.strftime("%Y-%m-%d"), time.strftime("%H:%M")),
		#[allow(deprecated)]
		None => format_message_time_legacy(msg.date),
	}
}

/// Format timestamp for messages without embedded `ts:` in their tag.
/// These predate ts: support and only have date-level granularity from file headers.
#[deprecated(since = "1.0.0", note = "all messages should have ts: in their tag by now")]
fn format_message_time_legacy(date: Date) -> String {
	format!("{} UNKNOWN UTC", date.strftime("%Y-%m-%d"))
}

fn format_display_content(content: &str, is_voice: bool) -> String {
	if is_voice {
		let text = content.strip_prefix("[voice] ").unwrap_or(content);
		return text.to_string();
	}
	content.to_string()
}
