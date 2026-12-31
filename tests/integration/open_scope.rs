//! `tg open --scope` shows every topic's messages from a time range in one file.
use crate::common::{self, GROUP_ID};

fn open_scope(ctx: &common::TestCtx, scope: &str) -> String {
	let out = ctx.cmd().env("EDITOR", "cat").args(["open", "--scope", scope]).output().unwrap();
	assert!(out.status.success(), "open --scope {scope} failed: {}", String::from_utf8_lossy(&out.stderr));
	String::from_utf8(out.stdout).unwrap()
}

fn ctx_with_two_topics() -> common::TestCtx {
	let ctx = common::TestCtx::new();
	let state = ctx.tmp.path().join("state/tg");
	std::fs::write(
		state.join("topics_metadata.json"),
		format!(r#"{{"groups":{{"{GROUP_ID}":{{"name":"testgroup","topics":{{"2":"general","3":"work"}}}}}}}}"#),
	)
	.unwrap();
	let now = jiff::Timestamp::now().to_zoned(jiff::tz::TimeZone::UTC);
	std::fs::write(
		ctx.topic_path(),
		format!(
			"## Jan 10, 2025\nten early <!-- msg:10 08:00:00 user -->\nten late <!-- msg:20 20:00:00 user -->\n\n## Jan 12, 2025\ntwelve <!-- msg:40 09:00:00 user -->\n\n## {}\nfresh <!-- msg:50 {} user -->\n",
			now.strftime("%b %d, %Y"),
			now.strftime("%H:%M:%S")
		),
	)
	.unwrap();
	std::fs::write(
		state.join("testgroup/work.md"),
		"undated <!-- msg:25 21:00:00 user -->\n\n## Jan 11, 2025\neleven <!-- msg:30 12:00:00 user -->\n",
	)
	.unwrap();
	ctx
}

#[test]
fn scope_selects_across_topics() {
	let ctx = ctx_with_two_topics();
	let shown = |scope: &str| {
		let out = open_scope(&ctx, scope);
		["ten early", "ten late", "undated", "eleven", "twelve", "fresh"]
			.into_iter()
			.filter(|m| out.contains(m))
			.collect::<Vec<_>>()
	};

	assert_eq!(shown("1h"), ["fresh"]);
	assert_eq!(
		shown("2025-01-10:2025-01-11"),
		["ten early", "ten late", "undated", "eleven"],
		"a bare end date covers that whole day"
	);
	assert_eq!(shown("2025-01-10T12:00:2025-01-12T08:59"), ["ten late", "undated", "eleven"]);
	assert_eq!(shown("2025-01-10T12:00:00:2025-01-12T09:00:00"), ["ten late", "undated", "eleven", "twelve"]);

	let out = open_scope(&ctx, "2025-01-10:2025-01-11");
	assert!(out.contains("## testgroup/general") && out.contains("## testgroup/work"), "topics not labelled: {out}");
}

#[test]
fn invalid_scope_is_rejected() {
	let ctx = ctx_with_two_topics();
	for args in [
		&["open", "--scope", "2025-01-12:2025-01-10"][..],
		&["open", "--scope", "nonsense:2025-01-10"],
		&["open", "general", "--scope", "1h"],
	] {
		let out = ctx.cmd().env("EDITOR", "cat").args(args).output().unwrap();
		assert!(!out.status.success(), "accepted {args:?}");
	}
}
