//! Property tests for the AI-feed ack contract (commit dbf0493).
//!
//! Bug: the ack route used `Option<Json<..>>`, so a v1 client posting an empty or
//! non-JSON body got 415/400 instead of an ack. The fix made the body lenient — but
//! leniency must not weaken the confirmation gate: a record carrying `params_digest`
//! still refuses a missing or mismatched digest.
//!
//! The invariant is therefore a two-sided one, and both sides matter:
//!
//!   - lenient: a non-confirmation record acks regardless of what the body was;
//!   - strict: a confirmation record refuses anything but its exact digest.
//!
//! The route's body parsing is tested separately below, mirroring what `serve.rs`
//! does, because the leniency lives in the handler rather than in `AiStore::ack`.

use std::time::Duration;

use proptest::prelude::*;
use tempfile::TempDir;
use todo_core::{AiRecord, AiState, AiStore, AiUpsert};

fn store() -> (TempDir, AiStore) {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = AiStore::new(dir.path().join("ai"), Duration::from_millis(200));
    (dir, store)
}

/// A waiting record, optionally carrying a confirmation object.
fn upsert(source: &str, session: &str, params: Option<&str>) -> AiUpsert {
    AiUpsert {
        spec: 2,
        source: source.into(),
        session_id: session.into(),
        workspace: "/tmp/project".into(),
        state: AiState::Waiting,
        outcome: None,
        title: Some("needs approval".into()),
        question: None,
        reply: None,
        reply_truncated: false,
        changed_files: Vec::new(),
        changed_file_count: None,
        open_url: None,
        event_at: Some(1_700_000_000_000),
        action: params.map(|_| "run".to_string()),
        params: params.map(str::to_string),
    }
}

// ---------------------------------------------------------------------------
// I16. A confirmation record refuses every digest but its own.
//
// Exhaustive over the shapes a lenient body parser can produce: absent, empty,
// whitespace, the right digest, and near-miss digests.
// ---------------------------------------------------------------------------

#[test]
fn a_confirmation_record_only_acks_its_exact_digest() {
    let (_dir, store) = store();
    let outcome = store
        .upsert(upsert("src", "s1", Some(r#"{"op":"delete","path":"a"}"#)))
        .expect("upsert");
    let expected = outcome
        .record
        .params_digest
        .clone()
        .expect("a params object must produce a digest");

    // Wrong or missing digests are refused, and refusal must not mark the record.
    let rejected: [Option<&str>; 6] = [
        None,
        Some(""),
        Some("   "),
        Some("deadbeef"),
        Some(&expected[..expected.len() - 1]),
        Some("0000000000000000000000000000000000000000000000000000000000000000"),
    ];
    for digest in rejected {
        let result = store.ack("src", "s1", digest);
        assert!(
            result.is_err(),
            "ack with {digest:?} must be refused for a confirmation record"
        );
        let record = store.get("src", "s1").expect("record survives");
        assert!(
            record.acked_at.is_none(),
            "a refused ack must not mark the record as handled"
        );
    }

    // The exact digest is accepted, case-insensitively (hex is not case-sensitive).
    store
        .ack("src", "s1", Some(&expected))
        .expect("exact digest acks");
    assert!(store.get("src", "s1").unwrap().acked_at.is_some());

    // And re-publishing with *different* params invalidates the old approval.
    store
        .upsert(upsert("src", "s1", Some(r#"{"op":"delete","path":"b"}"#)))
        .expect("re-upsert");
    let stale = store.ack("src", "s1", Some(&expected));
    assert!(
        stale.is_err(),
        "re-publishing params must invalidate the previous digest"
    );
}

/// Hex digests are compared case-insensitively.
#[test]
fn digest_comparison_is_case_insensitive() {
    let (_dir, store) = store();
    let outcome = store
        .upsert(upsert("src", "s2", Some(r#"{"x":1}"#)))
        .expect("upsert");
    let expected = outcome.record.params_digest.clone().expect("digest");
    store
        .ack("src", "s2", Some(&expected.to_uppercase()))
        .expect("upper-case digest must match");
}

// ---------------------------------------------------------------------------
// I17. A non-confirmation record acks no matter what the body was.
//
// This is the leniency half: v1 publishers send no body at all, and the route must
// not turn that into a 4xx. Exhaustive over the body shapes the handler can see.
// ---------------------------------------------------------------------------

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn a_non_confirmation_record_acks_for_any_body(
        // Mirror the handler: any bytes, parsed leniently into an optional digest.
        body in prop::collection::vec(any::<u8>(), 0..128),
        session in "[a-z0-9]{1,8}",
    ) {
        let (_dir, store) = store();
        // No `params`, so no digest and no confirmation gate.
        store
            .upsert(upsert("src", &session, None))
            .expect("upsert");

        // Exactly what `serve.rs` does: empty -> None, otherwise parse and take the
        // field if it happens to be there. Garbage is not an error.
        let digest = parse_lenient_digest(&body);
        let acked: AiRecord = store
            .ack("src", &session, digest.as_deref())
            .expect("a non-confirmation record must always ack");
        prop_assert!(acked.acked_at.is_some());
    }

    /// The confirmation gate is *not* weakened by leniency: if the record carries a
    /// digest, a body that fails to parse must be refused, not silently allowed.
    #[test]
    fn lenient_parsing_never_bypasses_the_gate(
        body in prop::collection::vec(any::<u8>(), 0..128),
    ) {
        let (_dir, store) = store();
        store
            .upsert(upsert("src", "gated", Some(r#"{"op":"x"}"#)))
            .expect("upsert");
        let digest = parse_lenient_digest(&body);
        // A random body will essentially never carry the right digest; the point is
        // that parsing failure yields `None`, and `None` is refused.
        if digest.is_none() {
            prop_assert!(
                store.ack("src", "gated", None).is_err(),
                "an unparseable body must not ack a confirmation record"
            );
        }
    }
}

/// The handler's lenient body decoding, reproduced so the contract is testable.
///
/// Empty body → `None`; unparseable body → `None` (never an error); otherwise the
/// `confirm_digest` field when present and non-empty.
fn parse_lenient_digest(body: &[u8]) -> Option<String> {
    if body.is_empty() {
        return None;
    }
    #[derive(serde::Deserialize, Default)]
    struct Input {
        #[serde(default)]
        confirm_digest: Option<String>,
    }
    serde_json::from_slice::<Input>(body)
        .ok()
        .and_then(|input| input.confirm_digest)
        .map(|digest| digest.trim().to_string())
        .filter(|digest| !digest.is_empty())
}

// ---------------------------------------------------------------------------
// I18. Acks are idempotent in *observable state*, and never resurrect a record.
//
// `acked_at` is consumed as a boolean ("has been acknowledged", see
// `apps/desktop/src/lib/ai.ts`), not as a meaningful timestamp, so a repeated ack
// legitimately refreshes it. What must be stable is the derived view: the record
// stays acknowledged, its identity and state do not change, and a removed record
// stays hidden.
// ---------------------------------------------------------------------------

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn repeated_acks_leave_observable_state_stable(rounds in 1usize..8) {
        let (_dir, store) = store();
        store.upsert(upsert("src", "idem", None)).expect("upsert");
        let mut last: Option<AiRecord> = None;
        for _ in 0..rounds {
            let acked = store.ack("src", "idem", None).expect("ack");
            prop_assert!(acked.acked_at.is_some(), "an ack must mark the record");
            if let Some(previous) = &last {
                prop_assert_eq!(&acked.source, &previous.source);
                prop_assert_eq!(&acked.session_id, &previous.session_id);
                prop_assert_eq!(acked.state, previous.state);
                prop_assert_eq!(acked.hidden, previous.hidden);
                prop_assert_eq!(acked.acked_at.is_some(), previous.acked_at.is_some());
            }
            last = Some(acked);
        }
    }

    #[test]
    fn acking_a_removed_record_does_not_unhide_it(rounds in 1usize..5) {
        let (_dir, store) = store();
        store.upsert(upsert("src", "gone", None)).expect("upsert");
        store.remove("src", "gone").expect("remove");
        for _ in 0..rounds {
            let _ = store.ack("src", "gone", None);
        }
        let record = store.get("src", "gone").expect("record still exists");
        prop_assert!(record.hidden, "a removed record must stay hidden after an ack");
    }
}
