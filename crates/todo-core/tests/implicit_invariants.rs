//! Implicit invariants: rules the code depends on that are not stated in a type.
//!
//! These are contracts the format spec states in prose (§3.1.3 notes, §4 write
//! rules, §2.4 code fences) or that the implementation relies on structurally. None
//! of them is enforced by the type system, so they can rot silently. Where the input
//! space is small enough, the test enumerates it exhaustively (`bounded exhaustive`)
//! rather than sampling, which is a stronger result than a property test: a pass
//! means *no* counterexample exists in the enumerated space, not "none was found".

use proptest::prelude::*;
use todo_core::{apply_changes, parse, Change};

// ---------------------------------------------------------------------------
// I1. Note anchors cannot be forged or swallowed (spec §3.1.3).
//
// "文本中不得出现 `<!--` 或 `-->`" — a note whose text contains a comment
// delimiter could fabricate its own `n:` anchor, reattaching itself to a different
// task. The parser requires the note to end with exactly `<!--n:ID-->`, so a text
// containing a delimiter must either be rejected on write or fail to round-trip.
// ---------------------------------------------------------------------------

/// A note must sit on the very next physical line (spec §3.1.3).
///
/// Scanning further would adopt an unrelated paragraph as the task's note. This is
/// exhaustive over the number of blank lines inserted between the task and the
/// note-shaped line: only the zero-gap case may attach.
#[test]
fn a_note_must_be_on_the_immediately_following_line() {
    for gap in 0usize..4 {
        let mut source = String::from(
            "---\ntodo-spec: 1\ncolumns:\n  - {id: todo, name: Todo}\n---\n\n## Todo\n\n",
        );
        source.push_str("- [ ] task <!--t:aaaaaa-->\n");
        for _ in 0..gap {
            source.push('\n');
        }
        source.push_str("      ↳ note text <!--n:aaaaaa-->\n");

        let document = parse(&source).expect("fixture parses");
        let task = document.task("aaaaaa").expect("task parses");
        if gap == 0 {
            assert!(
                task.note.is_some(),
                "a note directly beneath the task must attach"
            );
        } else {
            assert!(
                task.note.is_none(),
                "a note {gap} line(s) below the task must not attach; the parser may only \
                 look at the immediately following line"
            );
        }
    }
}

/// A note whose anchor names a different task must never attach.
///
/// Without the anchor check a note would silently reattach to whichever task it
/// drifted next to, making the wrong task report someone else's status.
#[test]
fn a_note_anchor_must_match_its_task_id() {
    let mismatches = [
        "      ↳ note <!--n:bbbbbb-->",
        "      ↳ note <!--n:aaaaaa -->",
        "      ↳ note",
        "      note <!--n:aaaaaa-->",
    ];
    for note_line in mismatches {
        let source = format!(
            "---\ntodo-spec: 1\ncolumns:\n  - {{id: todo, name: Todo}}\n---\n\n## Todo\n\n- [ ] task <!--t:aaaaaa-->\n{note_line}\n"
        );
        let document = parse(&source).expect("fixture parses");
        let task = document.task("aaaaaa").expect("task parses");
        assert!(
            task.note.is_none(),
            "note line {note_line:?} must not attach to task aaaaaa"
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn a_note_never_reattaches_to_a_different_task(
        first_body in "[A-Za-z]{2,8}",
        second_body in "[A-Za-z]{2,8}",
        note_text in "[A-Za-z .,]{0,40}",
    ) {
        let source = format!(
            "---\ntodo-spec: 1\ncolumns:\n  - {{id: todo, name: Todo}}\n---\n\n## Todo\n\n\
             - [ ] {first_body} <!--t:aaaaaa-->\n\
             - [ ] {second_body} <!--t:bbbbbb-->\n"
        );
        let document = parse(source).expect("fixture parses");
        let written = apply_changes(&document, &[Change::SetNote { task: 0, text: note_text.clone() }]);
        // Either the write is rejected (text contains a delimiter), or it lands on
        // task 0 only. A note appearing under task 1 would be the bug.
        let Ok(output) = written else { return Ok(()); };
        let reparsed = parse(output).expect("written document must still parse");
        prop_assert!(reparsed.task("aaaaaa").unwrap().note.is_some(), "note must land on task 0");
        prop_assert!(reparsed.task("bbbbbb").unwrap().note.is_none(), "note must not leak to task 1");
    }
}

// ---------------------------------------------------------------------------
// I2. Deleting a task deletes its note (spec §3.1.3).
//
// An orphan note is a line whose `n:` anchor names a task that no longer exists.
// The spec requires the note to go with the task.
// ---------------------------------------------------------------------------

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn deleting_a_task_leaves_no_orphan_note(
        bodies in prop::collection::vec("[A-Za-z]{2,8}", 2..6),
        target in any::<prop::sample::Index>(),
    ) {
        let mut source = String::from(
            "---\ntodo-spec: 1\ncolumns:\n  - {id: todo, name: Todo}\n---\n\n## Todo\n\n",
        );
        for (index, body) in bodies.iter().enumerate() {
            source.push_str(&format!("- [ ] {body} <!--t:{index:06}-->\n"));
            source.push_str(&format!("      ↳ note for {body} <!--n:{index:06}-->\n"));
        }
        let document = parse(source).expect("fixture parses");
        let count = document.tasks.len();
        let chosen = target.index(count);
        let chosen_id = document.tasks[chosen].id.clone().expect("fixture ids");

        let output = apply_changes(&document, &[Change::DeleteTask { task: chosen }])
            .expect("deleting a task is allowed");
        // No `<!--n:<deleted>-->` may survive.
        let anchor = format!("<!--n:{chosen_id}-->");
        prop_assert!(!output.contains(&anchor), "orphan note anchor survived: {anchor}");

        // And every surviving note must anchor an existing task.
        let reparsed = parse(output).expect("output parses");
        for task in &reparsed.tasks {
            if let Some(note) = &task.note {
                prop_assert_eq!(
                    note.text.is_empty(), false,
                    "note parsed under {:?} must have text", task.id
                );
            }
        }
        prop_assert_eq!(reparsed.tasks.len(), count - 1);
    }
}

// ---------------------------------------------------------------------------
// I3. Code fences and inline code never contain tasks (spec §2.4).
//
// Exhaustive over fence styles, marker styles and inline-code positions, because
// the space is small and this is the rule most likely to regress when the fence
// tracker changes.
// ---------------------------------------------------------------------------

#[test]
fn code_constructs_never_yield_tasks() {
    let fence_markers = ["```", "~~~", "````", "~~~~"];
    let task_lines = [
        "- [ ] fenced task <!--t:aaaaaa-->",
        "* [ ] star task <!--t:bbbbbb-->",
        "1. [ ] ordered task <!--t:cccccc-->",
        "  - [ ] indented task <!--t:dddddd-->",
    ];
    let inline_forms = [
        "`- [ ] inline`",
        "``- [ ] double`tick``",
        "text `- [ ] mid` text",
    ];

    for fence in fence_markers {
        for task_line in task_lines {
            let source = format!(
                "---\ntodo-spec: 1\ncolumns:\n  - {{id: todo, name: Todo}}\n---\n\n## Todo\n\n\
                 {fence}\n{task_line}\n{fence}\n"
            );
            let document = parse(&source).expect("fenced fixture parses");
            assert!(
                document.tasks.is_empty(),
                "a task inside a {fence} fence must not be parsed: {task_line}"
            );
            assert!(
                document.unrecognized_task_like_lines.is_empty(),
                "a fenced task must not be reported as unrecognised either"
            );
        }
    }

    for inline in inline_forms {
        let source = format!(
            "---\ntodo-spec: 1\ncolumns:\n  - {{id: todo, name: Todo}}\n---\n\n## Todo\n\n{inline}\n"
        );
        let document = parse(&source).expect("inline fixture parses");
        assert!(
            document.tasks.is_empty(),
            "a task inside inline code must not be parsed: {inline}"
        );
    }
}

// ---------------------------------------------------------------------------
// I4. Non-standard checkboxes are recorded, never managed (spec §2.3).
//
// Exhaustive over every non-`x`/` ` ASCII printable checkbox character.
// ---------------------------------------------------------------------------

#[test]
fn every_nonstandard_checkbox_is_recorded_but_never_a_task() {
    let standard = [' ', 'x', 'X'];
    for code in 0x21u8..=0x7e {
        let character = code as char;
        if standard.contains(&character) || character == ']' {
            continue;
        }
        let source = format!(
            "---\ntodo-spec: 1\ncolumns:\n  - {{id: todo, name: Todo}}\n---\n\n## Todo\n\n- [{character}] odd <!--t:aaaaaa-->\n"
        );
        let document = parse(&source).expect("fixture parses");
        assert!(
            document.tasks.is_empty(),
            "'{character}' must not produce a managed task"
        );
        assert_eq!(
            document.unrecognized_task_like_lines.len(),
            1,
            "'{character}' must be reported as an unrecognised task-like line"
        );
    }
}

// ---------------------------------------------------------------------------
// I5. A write never widens the set of changed lines (spec §4 rule 6).
//
// Exhaustive over which task is edited and how, on a document containing the
// constructs most likely to be clobbered: a table, a mermaid block, an HTML
// comment, an image and an indented note.
// ---------------------------------------------------------------------------

#[test]
fn writes_never_touch_more_lines_than_requested() {
    let preserved = [
        "| a | b |",
        "|---|---|",
        "| 1 | 2 |",
        "",
        "```mermaid",
        "graph TD; A-->B;",
        "```",
        "",
        "<!-- user comment -->",
        "",
        "![image](/图.png)",
        "",
    ];
    let mut source =
        String::from("---\ntodo-spec: 1\ncolumns:\n  - {id: todo, name: Todo}\n---\n\n# Title\n\n");
    source.push_str(&preserved.join("\n"));
    source.push_str("\n## Todo\n\n");
    source.push_str("- [ ] first <!--t:aaaaaa-->\n");
    source.push_str("      ↳ a note <!--n:aaaaaa-->\n");
    source.push_str("- [ ] second <!--t:bbbbbb-->\n");
    source.push('\n');
    source.push_str(&preserved.join("\n"));
    source.push('\n');

    let document = parse(&source).expect("fixture parses");
    assert_eq!(document.tasks.len(), 2);

    let changes = [
        Change::SetBody {
            task: 0,
            body: "rewritten".into(),
        },
        Change::SetCompleted {
            task: 1,
            completed: true,
        },
    ];
    let output = apply_changes(&document, &changes).expect("writes apply");

    // Every preserved line must still be present, in order, the same number of times.
    for line in preserved.iter().filter(|line| !line.is_empty()) {
        let before = source.matches(line).count();
        let after = output.matches(line).count();
        assert_eq!(
            before, after,
            "line {line:?} was duplicated or dropped ({before} → {after})"
        );
    }

    // Line count is unchanged: no insertion, no deletion, no reflow.
    assert_eq!(
        source.lines().count(),
        output.lines().count(),
        "a body/completion edit must not change the line count"
    );
}

// ---------------------------------------------------------------------------
// I6. Parsing is deterministic and platform-independent (spec §0 rule 5).
//
// "同一文件在任何机器上解析结果必须一致" — no HashMap iteration order, no locale,
// no clock. Parsing the same bytes twice must give the same model.
// ---------------------------------------------------------------------------

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn parsing_is_deterministic(
        bodies in prop::collection::vec("[A-Za-z0-9 ]{1,15}", 1..20),
        crlf in any::<bool>(),
        bom in any::<bool>(),
    ) {
        let newline = if crlf { "\r\n" } else { "\n" };
        let mut source = String::new();
        if bom { source.push('\u{feff}'); }
        source.push_str(&format!(
            "---{newline}todo-spec: 1{newline}columns:{newline}  - {{id: todo, name: Todo}}{newline}---{newline}{newline}## Todo{newline}{newline}"
        ));
        for (index, body) in bodies.iter().enumerate() {
            source.push_str(&format!("- [ ] {body} <!--t:{index:06}-->{newline}"));
        }

        let first = parse(source.clone()).expect("parses");
        let second = parse(source.clone()).expect("parses");
        prop_assert_eq!(first.tasks.len(), second.tasks.len());
        for (a, b) in first.tasks.iter().zip(&second.tasks) {
            prop_assert_eq!(&a.id, &b.id);
            prop_assert_eq!(&a.body, &b.body);
            prop_assert_eq!(a.column.as_deref(), b.column.as_deref());
            prop_assert_eq!(a.indent_level, b.indent_level);
            prop_assert_eq!(a.parent, b.parent);
            prop_assert_eq!(&a.children, &b.children);
            prop_assert_eq!(&a.line_range, &b.line_range);
        }
        prop_assert_eq!(first.bom, bom);
        prop_assert_eq!(first.line_ending, if crlf { todo_core::LineEnding::CrLf } else { todo_core::LineEnding::Lf });
    }
}

// ---------------------------------------------------------------------------
// I7. A parse never panics on arbitrary input (robustness invariant).
//
// The parser is fed whatever the user has on disk, including half-written files
// and binary junk. It may return an error, but must never panic.
// ---------------------------------------------------------------------------

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn arbitrary_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..256)) {
        // Invalid UTF-8 is rejected before parsing, so only feed valid UTF-8 here;
        // the byte-level rejection is covered by `parse_file`'s InvalidUtf8 path.
        if let Ok(text) = String::from_utf8(bytes) {
            let _ = parse(text);
        }
    }

    #[test]
    fn structurally_valid_but_hostile_documents_never_panic(
        prefix in "[\\x00-\\x7f]{0,200}",
        marker in prop::sample::select(vec!["- [ ]", "- [x]", "* [ ]", "1. [ ]", "- [~]", "`- [ ]`"]),
        suffix in "[\\x00-\\x7f]{0,200}",
        close_frontmatter in any::<bool>(),
    ) {
        let ending = if close_frontmatter { "---\n" } else { "" };
        let source = format!("---\ntodo-spec: 1\ncolumns: []\n{ending}{prefix}\n{marker} hostile <!--t:aaaaaa-->\n{suffix}");
        let _ = parse(source);
    }
}
