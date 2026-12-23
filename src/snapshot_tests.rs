//! Deterministic snapshot tests (`insta`) for YARM's core outputs.
//!
//! Run with `INSTA_UPDATE=no cargo nextest run --locked --all-features` in CI.
//! To intentionally update snapshots after a verified behavior change, review
//! diffs with `cargo insta review`.

use crate::resume::Saved;
use matrix_sdk::ruma::{EventId, RoomId};
use std::collections::BTreeMap;
use yarm::{formatting, verify};

#[test]
fn snapshot_formatting_markup_rich_message() {
    let html = concat!(
        "<h1>Quarterly Release Plan</h1>",
        "<p>See <a href='https://example.org/docs?a=1&amp;b=2'>release notes</a> ",
        "and ping @alice:example.org or #ops.</p>",
        "<blockquote><p>Keep idle CPU low.</p></blockquote>",
        "<table><thead><tr><th>Area</th><th>Owner</th></tr></thead>",
        "<tbody><tr><td>Sync</td><td>Ada</td></tr><tr><td>UI</td><td>Lin</td></tr></tbody></table>",
        "<ul><li>Verify <b>dark</b> &amp; <i>light</i> themes</li><li>Run <code>just verify</code></li></ul>",
        "<img src='file:///etc/passwd'><a href='javascript:alert(1)'>blocked</a>",
        "<mx-reply><p>Old quoted reply</p></mx-reply><p>Follow-up text</p>"
    );
    insta::assert_snapshot!(formatting::markup(html));
}

#[test]
fn snapshot_formatting_plain_mentions_and_links() {
    let input = concat!(
        "Hey @room and @alice:example.org, check #announcements. ",
        "Links: (https://example.org/path(1)), matrix:r/yarm:example.org, ",
        "and keep email user@example.org plain & escaped <tag>."
    );
    insta::assert_snapshot!(formatting::plain(input));
}

#[test]
fn snapshot_search_tantivy_queries() {
    let cases = [
        "feasib",
        "hi",
        "Prüfung & Matrix-Client!",
        "a verylongtokenthatexceedsthefortybytelimitfortantivy ok",
        "   ...   ",
    ];
    let rendered: Vec<(String, Option<String>)> = cases
        .iter()
        .map(|q| ((*q).to_owned(), verify::tantivy_query(q)))
        .collect();
    insta::assert_json_snapshot!(rendered);
}

#[test]
fn snapshot_search_highlight_excerpts() {
    let cases = [
        (
            "Meeting with Matthias Feurer about Prüfung & <GTK>",
            "prüfung",
        ),
        ("Alpha beta gamma delta", "missing gamma"),
        ("No match at all <script>&\"'", "zzz"),
    ];
    let rendered: Vec<String> = cases
        .iter()
        .map(|(text, needle)| verify::highlight_excerpt(text, needle))
        .collect();
    insta::assert_json_snapshot!(rendered);
}

#[test]
fn snapshot_markdown_message_payload() {
    let md = concat!(
        "# Agenda\n\n",
        "Ping [Alice](https://matrix.to/#/@alice:example.org) about `code`.\n\n",
        "> Quoted [Bob](https://matrix.to/#/@bob:example.org) must not become a mention.\n\n",
        "| Gate | Tier |\n| --- | --- |\n| Clippy | 1 |\n| Kani | 2 |"
    );
    let content = verify::markdown_message(md);
    insta::assert_json_snapshot!(content);
}

#[test]
fn snapshot_room_match_ranking() {
    let query = "ewald";
    let candidates = [
        ("Ewald", None, "People", "!r1:example.org"),
        ("Ewald Meyer", None, "People", "!r2:example.org"),
        ("Dr. Ewald", None, "People", "!r3:example.org"),
        ("Team Ewald Chat", None, "Rooms", "!r4:example.org"),
        (
            "General",
            Some("#ewald:example.org"),
            "Rooms",
            "!r5:example.org",
        ),
        ("Notes", None, "Ewald Group", "!r6:example.org"),
        ("Random", None, "Rooms", "!ewald-room:example.org"),
        (
            "Engineering Workflow And Live Demos",
            None,
            "Rooms",
            "!r8:example.org",
        ),
        ("Unrelated", None, "Rooms", "!r9:example.org"),
    ];
    let ranks: Vec<(&str, Option<u8>)> = candidates
        .iter()
        .map(|(name, alias, group, id)| {
            (
                *name,
                verify::room_match_rank(name, *alias, group, id, query),
            )
        })
        .collect();
    insta::assert_json_snapshot!(ranks);
}

#[test]
fn snapshot_resume_workspace_schema() {
    let room = RoomId::parse("!room:example.org").unwrap();
    let event = EventId::parse("$event1:example.org").unwrap();
    let mut activity = BTreeMap::new();
    activity.insert(room, 1_700_000_000_000);
    let mut drafts = BTreeMap::new();
    drafts.insert("!room:example.org".to_owned(), "Draft message".to_owned());
    let mut anchors = BTreeMap::new();
    anchors.insert("!room:example.org".to_owned(), event.clone());
    let mut thread_map = BTreeMap::new();
    thread_map.insert(event.clone(), "Thread reply draft".to_owned());
    let mut thread_drafts = BTreeMap::new();
    thread_drafts.insert("!room:example.org".to_owned(), thread_map);

    let saved = Saved {
        tabs: vec!["!room:example.org".to_owned()],
        active: Some("!room:example.org".to_owned()),
        activity,
        selected_at: 1_700_000_001,
        drafts,
        anchors,
        thread_drafts,
        thread: Some(("!room:example.org".to_owned(), event)),
    };
    insta::assert_json_snapshot!(saved);
}
