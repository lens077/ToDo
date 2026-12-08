//! Guards that parsing stays linear in the number of tasks.
//!
//! Parsing used to be quadratic: `indent_level` scanned every earlier task to find
//! the indent unit and, on the non-multiple path, scanned again to find the nearest
//! shallower line; parent lookup then scanned every earlier task a third time. On a
//! flat list every task has level 0, so `(0..index).rev().find(|i| level[i] < 0)`
//! never matched and walked the whole prefix before answering `None`.
//!
//! A wall-clock budget would be flaky, so these tests compare *ratios*: doubling the
//! input must not much more than double the work. The old code roughly tripled or
//! quadrupled per doubling at these sizes; linear code stays near 2x. Thresholds are
//! deliberately loose (3x) to absorb noise on loaded machines while still failing a
//! return to quadratic behaviour.

use std::time::{Duration, Instant};

use todo_core::parse;

fn flat(tasks: usize) -> String {
    let mut source =
        String::from("---\ntodo-spec: 1\ncolumns:\n  - {id: todo, name: Todo}\n---\n\n## Todo\n\n");
    for index in 0..tasks {
        source.push_str(&format!("- [ ] body {index} <!--t:{index:06}-->\n"));
    }
    source
}

fn nested(tasks: usize) -> String {
    let mut source =
        String::from("---\ntodo-spec: 1\ncolumns:\n  - {id: todo, name: Todo}\n---\n\n## Todo\n\n");
    for index in 0..tasks {
        source.push_str(&format!("- [ ] parent {index} <!--t:p{index:06}-->\n"));
        source.push_str(&format!("  - [ ] child {index} <!--t:c{index:06}-->\n"));
        source.push_str(&format!("    - [ ] leaf {index} <!--t:l{index:06}-->\n"));
    }
    source
}

/// Median of `samples` parses, which is far steadier than a single run.
fn median_parse(source: &str, samples: usize) -> Duration {
    // Warm the allocator and any lazily-initialised statics.
    for _ in 0..3 {
        let _ = parse(source).unwrap();
    }
    let mut timings: Vec<Duration> = (0..samples)
        .map(|_| {
            let started = Instant::now();
            let document = parse(source).unwrap();
            std::hint::black_box(document.tasks.len());
            started.elapsed()
        })
        .collect();
    timings.sort();
    timings[samples / 2]
}

fn assert_near_linear(label: &str, small: usize, large: usize, build: fn(usize) -> String) {
    // Small enough to be fast, large enough that the quadratic term dominates.
    let small_time = median_parse(&build(small), 9);
    let large_time = median_parse(&build(large), 9);
    let ratio = large_time.as_secs_f64() / small_time.as_secs_f64().max(f64::MIN_POSITIVE);
    // Doubling the task count: linear ≈ 2.0x, quadratic ≈ 4.0x. Fail above 3.0x.
    assert!(
        ratio < 3.0,
        "{label}: {small}→{large} tasks took {:.3}ms→{:.3}ms (ratio {ratio:.2}x). \
         Doubling the input must not much more than double the work; a ratio near 4x \
         means the per-task rescan is back.",
        small_time.as_secs_f64() * 1000.0,
        large_time.as_secs_f64() * 1000.0,
    );
}

#[test]
fn flat_parsing_is_linear_in_task_count() {
    assert_near_linear("flat", 4000, 8000, flat);
}

#[test]
fn nested_parsing_is_linear_in_task_count() {
    assert_near_linear("nested", 2000, 4000, nested);
}

/// Parsing must also be linear in *line* count for a document with few tasks, since
/// the unrecognised-line and fence scans walk every line once.
#[test]
fn prose_heavy_documents_parse_in_one_pass() {
    let build = |lines: usize| {
        let mut source = String::from(
            "---\ntodo-spec: 1\ncolumns:\n  - {id: todo, name: Todo}\n---\n\n## Todo\n\n",
        );
        for index in 0..lines {
            source.push_str(&format!("prose line {index} with some ordinary words\n"));
        }
        source.push_str("- [ ] one task <!--t:aaaaaa-->\n");
        source
    };
    assert_near_linear("prose", 20_000, 40_000, build);
}
