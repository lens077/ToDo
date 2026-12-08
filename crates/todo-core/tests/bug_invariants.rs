//! Property tests for invariants that historical bug fixes established.
//!
//! Each test names the bug it guards (commit subject or the TODO id that tracked it)
//! and states the invariant as a property over generated input rather than as a
//! handful of examples. The distinction matters: the original fixes were written
//! from single reproductions, so they only pinned the exact input a user reported.
//! These properties quantify over the whole input space the code claims to handle,
//! and shrink to a minimal counterexample when they fail.

use proptest::prelude::*;
use todo_core::parse;

// ---------------------------------------------------------------------------
// Parser: surgical writes never touch bytes outside the task they change.
//
// Invariant: for any document, editing one task's body/completion leaves every
// other line byte-identical and in the same order. This is the format spec's
// "人写的一切都要保住" rule; it is the property a surgical writer must never break.
// ---------------------------------------------------------------------------

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn editing_one_task_leaves_all_other_bytes_identical(
        // Keep the task text free of the metadata syntax so the fixture stays valid.
        bodies in prop::collection::vec("[A-Za-z0-9 ]{1,20}", 1..12),
        chosen in any::<prop::sample::Index>(),
        replacement in "[A-Za-z0-9 ]{1,20}",
    ) {
        let mut source = String::from(
            "---\ntodo-spec: 1\ncolumns:\n  - {id: todo, name: Todo}\n---\n\n## Todo\n\n",
        );
        // A table and a code fence are the two constructs a naive line splitter
        // mangles; they must survive untouched.
        source.push_str("| col | col |\n|---|---|\n| a | b |\n\n```text\n- [ ] not a task\n```\n\n");
        for (index, body) in bodies.iter().enumerate() {
            source.push_str(&format!("- [ ] {body} <!--t:{index:06}-->\n"));
        }
        let document = parse(source.clone()).unwrap();
        let task_count = document.tasks.len();
        prop_assume!(task_count > 0);
        let target = chosen.index(task_count);

        let changed = todo_core::apply_changes(
            &document,
            &[todo_core::Change::SetBody { task: target, body: replacement.clone() }],
        ).unwrap();

        let before: Vec<&str> = source.split_inclusive('\n').collect();
        let after: Vec<&str> = changed.split_inclusive('\n').collect();
        prop_assert_eq!(before.len(), after.len(), "line count must not change");
        let target_line = document.tasks[target].full_line_range.clone();
        for (index, (old, new)) in before.iter().zip(&after).enumerate() {
            let offset = source
                .split_inclusive('\n')
                .take(index)
                .map(str::len)
                .sum::<usize>();
            let inside = offset >= target_line.start && offset < target_line.end;
            if !inside {
                prop_assert_eq!(old, new, "line {} outside the edited task changed", index + 1);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Parser: writing an unchanged document reproduces the input byte for byte.
//
// Invariant: parse→apply_changes([]) is the identity on bytes. Any loss here means
// a read-only round trip through the tool silently rewrites the user's file.
// ---------------------------------------------------------------------------

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn empty_change_set_is_the_identity(
        bom in any::<bool>(),
        crlf in any::<bool>(),
        trailing_newline in any::<bool>(),
        task_count in 0usize..8,
        prose in "[A-Za-z0-9 ,.]{0,40}",
    ) {
        let newline = if crlf { "\r\n" } else { "\n" };
        let mut source = String::new();
        if bom { source.push('\u{feff}'); }
        source.push_str(&format!(
            "---{newline}todo-spec: 1{newline}unknown: keep-me{newline}columns:{newline}  - {{id: todo, name: Todo}}{newline}---{newline}{newline}"
        ));
        source.push_str(&format!("{prose}{newline}"));
        source.push_str(&format!("## Todo{newline}{newline}"));
        for index in 0..task_count {
            source.push_str(&format!("- [ ] body-{index} <!--t:{index:06}-->{newline}"));
        }
        if !trailing_newline {
            source = source.trim_end_matches(['\r', '\n']).to_string();
        }
        let document = parse(source.clone()).unwrap();
        let changed = todo_core::apply_changes(&document, &[]).unwrap();
        prop_assert_eq!(changed, source);
    }
}

// ---------------------------------------------------------------------------
// Parser: a `## ` heading that is not a declared column never owns tasks.
//
// Bug: v1 draft said tasks belong to the nearest upstream column, so a user's own
// section placed after "Done" made incomplete tasks look done. The revision made
// unmatched headings produce orphan tasks (`column: None`) instead.
// ---------------------------------------------------------------------------

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn undeclared_headings_never_produce_a_column(
        heading in "[A-Za-z0-9 ]{1,16}",
        declared in prop::collection::vec("[A-Za-z0-9]{2,8}", 1..4),
    ) {
        // Only interesting when the random heading is genuinely not a declared name.
        prop_assume!(!declared.iter().any(|name| name == &heading));
        let mut source = String::from("---\ntodo-spec: 1\ncolumns:\n");
        for (index, name) in declared.iter().enumerate() {
            source.push_str(&format!("  - {{id: c{index}, name: \"{name}\"}}\n"));
        }
        source.push_str("---\n\n");
        // Declared column first, then the user's own section.
        source.push_str(&format!("## {}\n- [ ] managed <!--t:aaaaaa-->\n\n", declared[0]));
        source.push_str(&format!("## {heading}\n- [ ] orphan <!--t:bbbbbb-->\n"));

        let document = parse(source).unwrap();
        let orphan = document.task("bbbbbb").expect("orphan task parses");
        prop_assert_eq!(&orphan.column, &None);
        let managed = document.task("aaaaaa").expect("managed task parses");
        prop_assert_eq!(managed.column.as_deref(), Some("c0"));
    }
}

// ---------------------------------------------------------------------------
// Parser: every task's reported byte range points at its own line.
//
// Invariant: `source[line_range] == source[full_line_range]` minus the line ending.
// The writer slices by these ranges, so an off-by-one corrupts a neighbouring line.
// ---------------------------------------------------------------------------

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn task_byte_ranges_are_exact(
        crlf in any::<bool>(),
        // First task is unindented: a 4-space line at the top of a document is a
        // CommonMark indented code block, not a task, and would make the fixture
        // assert the wrong number of tasks.
        rest in prop::collection::vec(0usize..3, 0..9),
    ) {
        let mut indents = vec![0usize];
        indents.extend(rest);
        let newline = if crlf { "\r\n" } else { "\n" };
        let mut source = format!("---{newline}todo-spec: 1{newline}columns:{newline}  - {{id: todo, name: Todo}}{newline}---{newline}{newline}## Todo{newline}{newline}");
        for (index, depth) in indents.iter().enumerate() {
            source.push_str(&format!(
                "{}- [ ] body {index} <!--t:{index:06}-->{newline}",
                "  ".repeat(*depth)
            ));
        }
        let document = parse(source.clone()).unwrap();
        prop_assert_eq!(document.tasks.len(), indents.len());
        for task in &document.tasks {
            let full = &source[task.full_line_range.clone()];
            let line = &source[task.line_range.clone()];
            prop_assert_eq!(line, full.trim_end_matches(['\r', '\n']));
            prop_assert!(task.body_range.start >= task.line_range.start);
            prop_assert!(task.body_range.end <= task.line_range.end);
            prop_assert!(task.checkbox_range.start >= task.line_range.start);
            prop_assert!(task.checkbox_range.end <= task.line_range.end);
        }
    }
}

// ---------------------------------------------------------------------------
// Parser: nesting is well-formed.
//
// Invariant: a task's parent always precedes it, every parent lists it as a child
// exactly once, and a parent's indent level is strictly smaller. This is the
// contract the board's subtree moves rely on.
// ---------------------------------------------------------------------------

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn nesting_is_well_formed(rest in prop::collection::vec(0usize..3, 0..15)) {
        let mut indents = vec![0usize];
        indents.extend(rest);
        let mut source = String::from(
            "---\ntodo-spec: 1\ncolumns:\n  - {id: todo, name: Todo}\n---\n\n## Todo\n\n",
        );
        for (index, depth) in indents.iter().enumerate() {
            source.push_str(&format!(
                "{}- [ ] body {index} <!--t:{index:06}-->\n",
                "  ".repeat(*depth)
            ));
        }
        let document = parse(source).unwrap();
        prop_assert_eq!(document.tasks.len(), indents.len());
        for (index, task) in document.tasks.iter().enumerate() {
            if let Some(parent) = task.parent {
                prop_assert!(parent < index, "parent must precede child");
                prop_assert!(
                    document.tasks[parent].indent_level < task.indent_level,
                    "parent indent {} must be below child indent {}",
                    document.tasks[parent].indent_level,
                    task.indent_level
                );
                prop_assert!(
                    document.tasks[parent].children.contains(&index),
                    "parent must list the child"
                );
            }
            for child in &task.children {
                prop_assert_eq!(document.tasks[*child].parent, Some(index));
            }
        }
    }
}

// ---------------------------------------------------------------------------
// URL normalisation: private/loopback targets are always rejected.
//
// Bug (fb7975a): normalisation accepted loopback, RFC1918, link-local and CGNAT
// hosts, so a pasted link could make the app fetch `169.254.169.254` (cloud
// metadata) or a service on the user's own machine. This is the SSRF guard.
// ---------------------------------------------------------------------------

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn private_ipv4_targets_are_never_accepted(
        // Pick a private range first, then a random host inside it. Filtering random
        // 32-bit addresses would reject almost every sample and abort the test.
        range in 0usize..5,
        a in any::<u8>(),
        b in any::<u8>(),
        c in any::<u8>(),
        d in any::<u8>(),
    ) {
        let address = match range {
            0 => std::net::Ipv4Addr::new(127, a, b, c),
            1 => std::net::Ipv4Addr::new(10, a, b, c),
            2 => std::net::Ipv4Addr::new(172, 16 + (a % 16), b, c),
            3 => std::net::Ipv4Addr::new(192, 168, a, b),
            4 => std::net::Ipv4Addr::new(169, 254, a, b),
            _ => std::net::Ipv4Addr::new(100, 64 + (a % 64), b, c),
        };
        let _ = d;
        let url = format!("http://{address}/article");
        prop_assert!(
            todo_core::normalize_reading_url(&url).is_err(),
            "{url} must be rejected as a private target"
        );
    }

    #[test]
    fn private_ipv6_targets_are_never_accepted(
        kind in 0usize..3,
        tail in any::<[u16; 6]>(),
    ) {
        let address = match kind {
            // ::1
            0 => std::net::Ipv6Addr::LOCALHOST,
            // fc00::/7 unique-local
            1 => std::net::Ipv6Addr::new(0xfc00 | (tail[0] & 0x01ff), tail[1], tail[2], tail[3], tail[4], tail[5], 0, 1),
            // fe80::/10 link-local
            _ => std::net::Ipv6Addr::new(0xfe80 | (tail[0] & 0x003f), tail[1], tail[2], tail[3], tail[4], tail[5], 0, 1),
        };
        let url = format!("http://[{address}]/article");
        prop_assert!(
            todo_core::normalize_reading_url(&url).is_err(),
            "{url} must be rejected as a private target"
        );
    }

    /// Loopback/local hostnames are rejected regardless of spelling.
    #[test]
    fn loopback_hostnames_are_never_accepted(
        label in "[a-z]{1,8}",
        prefix in prop::option::of("[a-z]{1,8}"),
    ) {
        let host = match &prefix {
            Some(prefix) => format!("{prefix}.{label}.local"),
            None => format!("{label}.localhost"),
        };
        let url = format!("https://{host}/x");
        prop_assert!(
            todo_core::normalize_reading_url(&url).is_err(),
            "{url} must be rejected as a local hostname"
        );
    }

    /// Glued links from a multi-line paste are rejected.
    ///
    /// Bug (1a55680): a paste folded newlines into spaces, producing
    /// `…%20https://…` URLs that were accepted and then always failed to fetch.
    #[test]
    fn glued_links_are_rejected(
        first in "[a-z]{2,10}",
        second in "[a-z]{2,10}",
        separator in prop::sample::select(vec![" ", "  ", "\t", "%20"]),
    ) {
        let url = format!("https://{first}.example.com/{separator}https://{second}.example.com/");
        prop_assert!(
            todo_core::normalize_reading_url(&url).is_err(),
            "{url} must be rejected as two glued links"
        );
    }
}

// ---------------------------------------------------------------------------
// URL normalisation: a well-formed public URL is always accepted, and the
// fragment is dropped so the same article deduplicates across anchors.
// ---------------------------------------------------------------------------

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn public_urls_are_accepted_and_fragments_dropped(
        label in "[a-z]{2,12}",
        path in "[a-z0-9/]{0,20}",
        fragment in "[a-z0-9]{0,8}",
    ) {
        // 93.184.216.x is public documentation space, not a private range.
        let url = format!("https://{label}.example.com/{path}#{fragment}");
        let normalized = todo_core::normalize_reading_url(&url)
            .expect("a public https URL must be accepted");
        prop_assert!(!normalized.contains('#'), "fragment must be dropped: {normalized}");
        prop_assert!(normalized.starts_with("https://"));
    }
}

// ---------------------------------------------------------------------------
// Today band partition.
//
// Bug (6c2e908): a P1 task with no due date matched no band, so the landing view
// that claims to answer "what should I do now" hid the highest-priority item.
//
// The bands are a *near-term* view, not a full partition: `upcoming` is labelled
// "7 天内" in the UI, so work due further out deliberately stays off the landing
// view while remaining on the board. The invariant is therefore scoped:
//   - overdue / today / upcoming / next are pairwise disjoint;
//   - no completed task appears in any band;
//   - every open task due within the next 7 days, or with no due date, appears in
//     exactly one band.
// ---------------------------------------------------------------------------

#[test]
fn near_term_bands_partition_actionable_work() {
    use std::collections::HashSet;

    let today = chrono::NaiveDate::from_ymd_opt(2026, 6, 15).unwrap();
    let within_horizon = [
        None,
        Some(today - chrono::Duration::days(3)),
        Some(today),
        Some(today + chrono::Duration::days(3)),
        Some(today + chrono::Duration::days(7)),
    ];
    // Due beyond the 7-day horizon: expected to be absent from every band.
    let beyond_horizon = [
        Some(today + chrono::Duration::days(8)),
        Some(today + chrono::Duration::days(30)),
    ];

    for due in within_horizon.into_iter().chain(beyond_horizon) {
        let mut source = String::from(
            "---\ntodo-spec: 1\ncolumns:\n  - {id: todo, name: Todo}\n  - {id: done, name: Done, type: done}\n---\n\n## Todo\n\n",
        );
        source.push_str("- [ ] open <!--t:aaaaaa-->");
        if let Some(due) = due {
            source.push_str(&format!(" 📅{due}"));
        }
        source.push('\n');
        // A completed task in the done column, same due date.
        source.push_str("\n## Done\n\n- [x] closed <!--t:bbbbbb-->");
        if let Some(due) = due {
            source.push_str(&format!(" 📅{due}"));
        }
        source.push('\n');

        let document = parse(source).expect("fixture parses");
        let snapshot = snapshot_for(&document, today);
        let bands = [
            &snapshot.today.overdue,
            &snapshot.today.today,
            &snapshot.today.upcoming,
            &snapshot.today.next,
        ];

        let mut seen: HashSet<&str> = HashSet::new();
        for band in bands {
            for task in band.iter() {
                let id = task.id.as_deref().expect("fixture tasks carry ids");
                assert!(
                    seen.insert(id),
                    "task {id} appeared in more than one band (due={due:?})"
                );
            }
        }
        assert!(
            !seen.contains("bbbbbb"),
            "a completed task must not appear in any band (due={due:?})"
        );

        let in_horizon = due.is_none_or(|due| due <= today + chrono::Duration::days(7));
        if in_horizon {
            assert!(
                seen.contains("aaaaaa"),
                "an open task due within 7 days (or undated) must appear in a band (due={due:?})"
            );
        } else {
            assert!(
                !seen.contains("aaaaaa"),
                "work beyond the 7-day horizon stays off the landing view (due={due:?})"
            );
        }
    }
}

/// Build the Today view for a parsed document at a fixed "today".
fn snapshot_for(
    document: &todo_core::Document,
    today: chrono::NaiveDate,
) -> todo_core::DesktopSnapshot {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("TODO.md");
    std::fs::write(&path, &document.source).unwrap();
    let mut backend = todo_core::DesktopBackend::with_clock(
        std::time::Duration::from_secs(2),
        std::sync::Arc::new(FixedClock { today }),
    );
    backend.open_project(dir.path().to_str().unwrap()).unwrap()
}

#[derive(Debug)]
struct FixedClock {
    today: chrono::NaiveDate,
}

impl todo_core::Clock for FixedClock {
    fn now_utc(&self) -> chrono::DateTime<chrono::Utc> {
        self.today.and_hms_opt(12, 0, 0).unwrap().and_utc()
    }

    fn local_today(&self) -> chrono::NaiveDate {
        self.today
    }
}
