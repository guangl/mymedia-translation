use super::{
    BATCH, Batches, COUNT_LIMIT, JOB_SPLITS, TEXT_LIMIT, WINDOW_SPLITS, classify, metadata_batches,
};
use std::task::{Context, Poll, Waker};
#[test]
fn refuses_unknown_stages_and_permanent_failures() {
    let d = classify(
        502,
        "provider_quota",
        "private",
        Some(COUNT_LIMIT as u64),
        true,
        false,
    );
    assert!(!d.retryable && !d.split_batch && d.index.is_none());
    assert_eq!(d.stage, "service");
    let d = classify(502, "output_count", "translation", Some(1), true, false);
    assert!(d.retryable && d.split_batch);
    assert!(!classify(502, "output_count", "translation", None, false, false).retryable);
}

#[test]
fn resumption_preserves_boundaries_and_children_do_not_retry() {
    let mut plan = Batches::new(14, 6, true);
    let first = plan.current().unwrap();
    assert!(first.retry(0, true) && first.can_split(0, true));
    assert!(!first.can_split(1, true) && !first.can_split(0, false));
    plan.split();
    for (start, end) in [(6, 9), (9, 12), (12, 14)] {
        let batch = plan.current().unwrap();
        assert_eq!((batch.start, batch.end), (start, end));
        assert_eq!(batch.retry(0, true), start == 12);
        plan.accept();
    }
    assert!(plan.current().is_none());
    assert!(
        !Batches::new(4, 0, false)
            .current()
            .unwrap()
            .can_split(0, true)
    );
}

#[test]
fn groups_metadata_by_both_limits_and_skips_oversize_fields() {
    let key = String::from("a");
    let large = "文".repeat(TEXT_LIMIT);
    let oversized = "x".repeat(TEXT_LIMIT + 1);
    let mut fields = vec![(&key, &key); COUNT_LIMIT];
    fields.extend([
        (&key, &large),
        (&key, &large),
        (&key, &oversized),
        (&key, &key),
    ]);
    assert_eq!(
        metadata_batches(&fields)
            .map(|b| b.len())
            .collect::<Vec<_>>(),
        [COUNT_LIMIT, 1, 1, 1]
    );
}

#[test]
fn classifies_known_errors_without_exposing_unknown_gateway_text() {
    for code in "unauthorized not_found method_not_allowed body_too_large batch_too_large unsupported_media_type invalid_json invalid_request invalid_language invalid_count invalid_text text_too_long invalid_fields invalid_context busy provider_auth provider_quota provider_model provider_timeout provider_unavailable provider_rate_limit provider_rejected provider_content_filtered provider_too_large provider_read provider_invalid_json provider_truncated provider_empty output_invalid_json output_count output_invalid_text output_markup".split_whitespace() {
        let d=classify(502,code,"proofread",None,true,false);
        assert_eq!(d.code,code);
        assert!(!d.message.is_empty());
        assert_eq!(d.split_batch,code.starts_with("output_"));
    }
    for status in [302, 400, 401, 404, 405, 413, 415, 429, 502, 503, 504, 500] {
        let d = classify(status, "secret", "request", None, true, true);
        assert_eq!(d.code, "http");
        assert!(!d.message.contains("secret"));
        assert_eq!(d.split_batch, status == 502);
    }
}

#[test]
fn caps_failed_windows_and_preserves_the_original_order() {
    let mut plan = Batches::new(3 * BATCH, 0, true);
    plan.accept();
    let mut accepted = Vec::new();
    let mut splits = [0; 3];
    while let Some(batch) = plan.current() {
        assert!(!batch.retry(0, false));
        if batch.can_split(0, true) {
            splits[batch.start / BATCH] += 1;
            plan.split();
        } else {
            plan.split();
            assert_eq!(plan.current().unwrap().end, batch.end);
            accepted.extend(batch.start..batch.end);
            plan.accept();
        }
    }
    assert_eq!(splits, [WINDOW_SPLITS, JOB_SPLITS - WINDOW_SPLITS, 0]);
    assert_eq!(accepted, (0..3 * BATCH).collect::<Vec<_>>());
}

#[test]
fn gateway_retries_only_an_explicit_transient_failure() {
    for (reply, expected) in [
        (Ok("first"), Some("first")),
        (Err((Some(502), true)), Some("second")),
        (Err((Some(502), false)), None),
        (Err((Some(503), true)), None),
        (Err((None, true)), None),
    ] {
        let mut calls = 0;
        let result = {
            let future = super::retry_gateway(reply, async || {
                calls += 1;
                Some("second")
            });
            std::pin::pin!(future).poll(&mut Context::from_waker(Waker::noop()))
        };
        assert_eq!(result, Poll::Ready(expected));
        assert_eq!(calls, usize::from(expected == Some("second")));
    }
    assert!(!super::valid_metadata_text("a\0b"));
}

#[test]
fn standby_requires_both_endpoints_to_allow_splitting() {
    assert!(super::switch(false, "connect"));
    for code in ["provider_unavailable", "provider_rate_limit"] {
        assert!(!super::repeat(true, code));
        assert!(super::switch(true, code));
        assert!(!super::switch(false, code));
    }
    assert!(super::repeat(true, "busy"));
    assert!(!super::repeat(false, "busy"));
    assert!(super::rpc_retry(false, None, false, None));
    assert!(!super::rpc_retry(false, None, true, None));
    assert_eq!(super::combined_split(true, None), None);
    assert_eq!(super::combined_split(false, Some(true)), Some(false));
    assert_eq!(super::combined_split(true, Some(false)), Some(false));
}

struct Mock {
    calls: Vec<u64>,
    split: bool,
    retry: bool,
    succeed: bool,
}
impl super::Transport for Mock {
    type Value = ();
    type Error = &'static str;
    async fn attempt(
        &mut self,
        delay: std::time::Duration,
    ) -> Result<(), super::Rejection<&'static str>> {
        self.calls.push(delay.as_secs());
        if self.succeed {
            return Ok(());
        }
        Err(super::Rejection {
            error: "blocked",
            split: self.split,
            retry: self.retry,
        })
    }
}

#[test]
fn submission_bounds_retries_and_does_not_repeat_reduced_batches() {
    for (split, retry, expected) in [
        (true, true, vec![0]),
        (false, true, vec![0, 1, 3]),
        (false, false, vec![0]),
    ] {
        let mut plan = super::Batches::new(12, 0, true);
        for reduced in [false, true] {
            let mut mock = Mock {
                calls: vec![],
                succeed: false,
                split,
                retry,
            };
            let result = {
                let future = plan.current().unwrap().submit(&mut mock);
                std::pin::pin!(future).poll(&mut Context::from_waker(Waker::noop()))
            };
            if reduced {
                assert_eq!(mock.calls, [0]);
            } else {
                assert_eq!(mock.calls, expected);
            }
            assert_eq!(
                result,
                Poll::Ready(if split { Ok(None) } else { Err("blocked") })
            );
            plan.split();
        }
    }
}

#[test]
fn only_retryable_gateway_failures_split_episode_and_work() {
    for (hint, remote, retry, expected) in [
        (false, true, true, false),
        (true, false, false, true),
        (true, true, false, false),
        (true, true, true, true),
    ] {
        assert_eq!(super::split(hint, remote, retry), expected);
    }
    assert!(super::local_split("unexpected_translation_count"));
    assert!(!super::local_split("provider_timeout"));
    assert!(!super::rpc_retry(true, None, false, None));
    assert!(!super::rpc_retry(false, Some(false), false, None));
    for (code, hint, expected) in [
        ("provider_timeout", true, true),
        ("unknown", true, false),
        ("provider_timeout", false, false),
    ] {
        assert_eq!(
            super::rpc_retry(false, Some(true), true, Some((code, hint))),
            expected
        );
    }
    for (status, code, typed, rejected) in [
        (429, Some("resource_exhausted"), false, true),
        (429, None, false, false),
        (400, None, false, false),
        (429, Some("resource_exhausted"), true, false),
    ] {
        assert_eq!(super::rejected(status, code, typed).is_some(), rejected);
    }
    assert!(!super::valid_metadata_text(" "));
    assert!(super::valid_metadata_text(&"界".repeat(8000)));
    assert!(!super::valid_metadata_text(&"界".repeat(8001)));
}

#[test]
fn successful_batch_completes_without_a_retry() {
    let mut mock = Mock {
        calls: vec![],
        split: false,
        retry: true,
        succeed: true,
    };
    let mut plan = super::Batches::new(1, 0, true);
    let result = {
        let future = plan.current().unwrap().submit(&mut mock);
        std::pin::pin!(future).poll(&mut Context::from_waker(Waker::noop()))
    };
    assert_eq!(result, Poll::Ready(Ok(Some(()))));
    assert_eq!(mock.calls, [0]);
}
