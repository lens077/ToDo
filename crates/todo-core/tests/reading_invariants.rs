//! Property tests for the reading-library invariants that historical fixes pinned.
//!
//! Each block names the commit that established the rule. These complement
//! `tests/bug_invariants.rs`, which covers the TODO.md format; this file covers the
//! reading library and sync convergence, where the bugs were about *data* silently
//! drifting between devices rather than about a file being rewritten.

use proptest::prelude::*;
use tempfile::TempDir;
use todo_core::{js_unescape, ReadingArticleDetail, ReadingStore};

fn store() -> (TempDir, ReadingStore) {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = ReadingStore::new(dir.path().join("reading"));
    (dir, store)
}

/// Build a pulled detail with a chosen save time and body size.
///
/// No `images/…` references and no cover path, so `save_pulled` performs no
/// network I/O and the test stays hermetic.
fn pulled(id: &str, url: &str, added_at: i64, word_count: u32) -> ReadingArticleDetail {
    ReadingArticleDetail {
        article: todo_core::ReadingArticle {
            id: id.to_string(),
            url: url.to_string(),
            title: format!("title {id}"),
            site_name: "example.com".into(),
            excerpt: String::new(),
            byline: None,
            cover_path: None,
            word_count,
            reading_minutes: 1,
            added_at,
            last_opened_at: None,
            progress_percent: 0,
            progress_anchor: None,
            read_at: None,
            annotation_count: 0,
            parse_status: "ok".into(),
            parse_error: String::new(),
            kind: "article".into(),
            updated_at: None,
        },
        content_html: if word_count > 0 {
            "<p>正文</p>".into()
        } else {
            String::new()
        },
        markdown: None,
        image_dir: String::new(),
        annotations: Vec::new(),
        context: Default::default(),
    }
}

// ---------------------------------------------------------------------------
// I8. `added_at` converges to the earliest known save time (commit 56d3781).
//
// Bug: push omitted `addedAt`, so server stubs were created with `added_at = now`.
// Every pulled article then read "1 minute ago" and ordering collapsed. The fix has
// three parts, and the invariant is what they must jointly produce:
//
//   - `add_failed_with(url, Some(t))` seeds a stub with the *source* save time;
//   - `heal_added_at` only moves the value earlier (`WHERE added_at > ?2`);
//   - `save_pulled` takes `min(local, remote)`.
//
// Net rule: after any number of pushes and pulls, both sides hold the earliest save
// time ever seen, and a further round changes nothing (idempotent convergence).
// ---------------------------------------------------------------------------

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn added_at_heals_to_the_earliest_value(
        original in 1_000_000_000_000i64..2_000_000_000_000,
        drift in 0i64..1_000_000_000_000,
        server_first in any::<bool>(),
    ) {
        let (_dir, store) = store();
        let url = "https://example.com/article";
        let later = original + drift;

        // Two devices saved the same link; one clock/time is earlier. Seed the local
        // library with whichever value arrives first.
        let (local_seed, remote_seed) = if server_first {
            (later, original)
        } else {
            (original, later)
        };
        store.add_failed_with(url, Some(local_seed)).expect("seed local");

        // The remote side sends its own value; `save_pulled` must take the min.
        // word_count == 0 on both sides so the update branch actually runs.
        let detail = pulled("remote-id", url, remote_seed, 0);
        store.save_pulled(&detail, "https://sync.example.com", None)
            .expect("pull applies");

        let after = store.list().expect("list").into_iter().next().expect("one article");
        prop_assert_eq!(
            after.added_at,
            original,
            "after a pull both sides must hold the earliest save time (local {}, remote {})",
            local_seed,
            remote_seed
        );
    }

    /// `heal_added_at` must be monotone: it never moves the value later, and it is
    /// idempotent once converged.
    #[test]
    fn heal_added_at_only_moves_earlier_and_is_idempotent(
        seeded in 1_000_000_000_000i64..2_000_000_000_000,
        candidate in 1_000_000_000_000i64..2_000_000_000_000,
    ) {
        let (_dir, store) = store();
        let url = "https://example.com/heal";
        let seeded_article = store
            .add_failed_with(url, Some(seeded))
            .expect("seed");
        let id = seeded_article.article.id.clone();

        let healed = store.heal_added_at(&id, candidate).expect("heal");
        prop_assert_eq!(
            healed.added_at,
            seeded.min(candidate),
            "healing must take the minimum, never move the value later"
        );

        // Idempotent: healing again with the same value changes nothing.
        let again = store.heal_added_at(&id, candidate).expect("heal again");
        prop_assert_eq!(again.added_at, healed.added_at);

        // And healing with a later value must not regress.
        let later = seeded.max(candidate).saturating_add(1_000);
        let third = store.heal_added_at(&id, later).expect("heal later");
        prop_assert_eq!(
            third.added_at, healed.added_at,
            "a later value must never overwrite the converged earliest time"
        );
    }

    /// Convergence is reached in one round and then stays put: the sync filters
    /// compare `added_at` for equality, so a value that keeps moving would make
    /// every round re-push the same article forever.
    #[test]
    fn added_at_stops_moving_after_one_round(
        a in 1_000_000_000_000i64..2_000_000_000_000,
        b in 1_000_000_000_000i64..2_000_000_000_000,
    ) {
        let (_dir, store) = store();
        let url = "https://example.com/round";
        store.add_failed_with(url, Some(a)).expect("seed");

        let first = store
            .save_pulled(&pulled("rid", url, b, 0), "https://sync.example.com", None)
            .expect("pull")
            .article
            .added_at;
        prop_assert_eq!(first, a.min(b));

        // Second round with the same remote value must be a no-op.
        let second = store
            .save_pulled(&pulled("rid", url, b, 0), "https://sync.example.com", None)
            .expect("pull again")
            .article
            .added_at;
        prop_assert_eq!(second, first, "a converged value must not move again");
    }

    /// A stub seeded with an explicit save time keeps it, rather than stamping "now".
    ///
    /// This is the direct regression for the push-side half of 56d3781: the server
    /// used to create stubs at `now`, so every pulled article showed the sync time.
    #[test]
    fn a_stub_seeded_with_a_save_time_keeps_it(
        seeded in 1_000_000_000_000i64..2_000_000_000_000,
        suffix in "[a-z0-9]{1,12}",
    ) {
        let (_dir, store) = store();
        let url = format!("https://example.com/{suffix}");
        let detail = store.add_failed_with(&url, Some(seeded)).expect("stub");
        prop_assert_eq!(detail.article.added_at, seeded);
        prop_assert_eq!(detail.article.parse_status.as_str(), "failed");
    }
}

// ---------------------------------------------------------------------------
// I9. `js_unescape` never drops characters (commit 283baf5).
//
// Bug: the new WeChat body page carries its HTML inside a `\x3c`-escaped JS string.
// The unescape must decode valid escapes while emitting malformed ones verbatim —
// a decoder that silently skips a bad escape eats the rest of the article.
// ---------------------------------------------------------------------------

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// An unrecognised escape keeps its *character* (the backslash is dropped).
    ///
    /// That is JS semantics for `\\q` → `q`, and it is what the implementation
    /// does. The invariant that matters is that no *payload* character is lost.
    #[test]
    fn invalid_escapes_keep_their_character(
        prefix in "[A-Za-z0-9 ]{0,20}",
        marker in "[A-Za-z0-9!@#$%^&*()_+=\\[\\]{};:'\",.<>/?|~`-]",
        suffix in "[A-Za-z0-9 ]{0,20}",
    ) {
        // Only interesting when the marker begins no valid escape.
        prop_assume!(!matches!(marker.as_str(), "x" | "X" | "u" | "n" | "r" | "t" | "b" | "f"));
        let input = format!("{prefix}\\{marker}{suffix}");
        let output = js_unescape(&input);
        let expected = format!("{prefix}{marker}{suffix}");
        prop_assert_eq!(output, expected, "only the backslash may be dropped");
    }

    /// A truncated hex escape is preserved with the backslash, not swallowed.
    #[test]
    fn truncated_hex_escapes_are_preserved(
        digits in "[0-9a-fA-F]{0,3}",
        form in prop::sample::select(vec!["x", "X", "u"]),
        // Non-hex tail: otherwise the take() would complete the escape and this
        // would test the success path instead of the malformed one.
        tail in "[g-zG-Z]{0,6}",
    ) {
        let needed = if form == "u" { 4 } else { 2 };
        prop_assume!(digits.len() < needed);
        let input = format!("\\{form}{digits}{tail}");
        let output = js_unescape(&input);
        // Nothing may be lost: every input character is either decoded (impossible
        // here) or reproduced. Compare against the input directly.
        prop_assert_eq!(output, input, "a truncated escape must be preserved");
    }

    /// Output length is a lower bound of input length: decoding only ever contracts
    /// (2→1, 4→1, 6→1), never expands, and never deletes.
    #[test]
    fn unescape_never_expands_and_never_empties_nonempty_input(
        input in r"([^\\]|\\.){0,40}",
    ) {
        let output = js_unescape(&input);
        prop_assert!(
            output.chars().count() <= input.chars().count(),
            "decoding must not expand: {input:?} -> {output:?}"
        );
        if !input.is_empty() {
            prop_assert!(!output.is_empty(), "non-empty input must not vanish");
        }
    }

    /// Valid escapes decode to the character they name.
    #[test]
    fn valid_hex_escapes_decode(code in 0x20u32..0xd800) {
        let input = format!("\\u{code:04x}");
        let expected = char::from_u32(code).expect("valid scalar");
        prop_assert_eq!(js_unescape(&input), expected.to_string());
    }
}

// ---------------------------------------------------------------------------
// I10. The WeChat JS-literal fallback is gated to WeChat pages only (283baf5).
//
// Bug: extraction produced an empty shell on the new page shape, and the fallback
// that fixed it must never leak into ordinary sites — a normal page whose HTML
// happens to contain the same literal would otherwise have its body replaced by
// attacker-shaped JS content.
// ---------------------------------------------------------------------------

#[test]
fn the_js_literal_fallback_is_reachable_only_through_wechat_urls() {
    // `is_wechat_article` is private; the observable contract is that only
    // mp.weixin.qq.com hosts are treated as WeChat. Pin the host rule that the
    // gating depends on, so a change here fails loudly.
    let wechat = [
        "https://mp.weixin.qq.com/s/abc",
        "https://mp.weixin.qq.com/s?__biz=MzA",
        "http://mp.weixin.qq.com/mp/profile_ext?x=1",
    ];
    for url in wechat {
        assert!(
            todo_core::is_wechat_content_link(url),
            "{url} must be recognised as a WeChat content link"
        );
    }

    let not_wechat = [
        "https://example.com/s/abc",
        "https://mp.weixin.qq.com.evil.example/s/abc",
        "https://notmp.weixin.qq.com/s/abc",
        "https://example.com/?u=mp.weixin.qq.com",
    ];
    for url in not_wechat {
        assert!(
            !todo_core::is_wechat_content_link(url),
            "{url} must not be treated as WeChat"
        );
    }
}

// ---------------------------------------------------------------------------
// I11. `parse_status` and `parse_error` never contradict each other (1a55680).
//
// Bug: meta-only WeChat pages (video/image messages) were marked "no readable
// body", and the failure reason was never persisted, so the UI showed a blank
// status with no explanation. Invariant: a successful or pending parse always
// carries an empty error, and a failed parse always carries a reason.
// ---------------------------------------------------------------------------

/// Read the `(status, error)` pair for the single article in the store.
fn status_of(store: &ReadingStore) -> (String, String) {
    let article = store
        .list()
        .expect("list")
        .into_iter()
        .next()
        .expect("one article");
    (article.parse_status, article.parse_error)
}

#[test]
fn a_failed_parse_always_carries_a_reason() {
    let (_dir, store) = store();
    let detail = store
        .add_failed("https://example.com/broken")
        .expect("add failed");
    let (status, error) = status_of(&store);
    assert_eq!(status, "failed");
    assert_eq!(
        error, "",
        "a freshly seeded stub has no attempt yet, so no error is recorded"
    );

    store
        .mark_failed(&detail.article.id, "抓取超时")
        .expect("mark failed");
    let (status, error) = status_of(&store);
    assert_eq!(status, "failed");
    assert_eq!(
        error, "抓取超时",
        "a failed attempt must persist its reason"
    );
}

#[test]
fn pending_and_ok_parses_never_carry_an_error() {
    let (_dir, store) = store();
    let detail = store
        .add_failed("https://example.com/retry")
        .expect("add failed");
    store
        .mark_failed(&detail.article.id, "第一次失败")
        .expect("fail once");
    assert!(!status_of(&store).1.is_empty());

    // Re-queueing for retry must clear the stale reason.
    store
        .mark_pending(&detail.article.id)
        .expect("mark pending");
    let (status, error) = status_of(&store);
    assert_eq!(status, "pending");
    assert_eq!(error, "", "a pending parse must not carry a stale error");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    /// Whatever sequence of state transitions is applied, the pair stays consistent:
    /// `failed` implies a non-empty reason *after an attempt*, and any other status
    /// implies an empty one.
    #[test]
    fn status_and_error_never_contradict(
        steps in prop::collection::vec(0u8..3, 1..12),
        reason in "[A-Za-z0-9 ]{1,20}",
    ) {
        let (_dir, store) = store();
        let detail = store
            .add_failed("https://example.com/machine")
            .expect("add failed");
        let id = detail.article.id.clone();
        let mut attempted = false;

        for step in steps {
            match step {
                0 => {
                    store.mark_failed(&id, &reason).expect("fail");
                    attempted = true;
                }
                1 => store.mark_pending(&id).expect("pending"),
                _ => store.mark_retrying(&id).expect("retrying"),
            }
            let (status, error) = status_of(&store);
            match status.as_str() {
                "failed" => {
                    prop_assert!(
                        !attempted || !error.is_empty(),
                        "a failed parse after an attempt must carry a reason"
                    );
                }
                "pending" | "ok" => {
                    prop_assert_eq!(&error, "", "status {} must not carry an error", status);
                }
                other => prop_assert!(false, "unexpected status {other}"),
            }
        }
    }
}
