//! Media-reupload batching for the whatsapp backend: the
//! reupload batcher (a 100 ms coalesce window over the
//! library's `MediaReupload::request_many`), the executor that
//! runs a batch against the protocol client, and the session's
//! media-retry second attempts that ask through the batcher.
//! Split out of `util` and `session` so neither legacy file
//! grows (module fences: legacy ceilings only shrink).

use whatsapp_rust::prelude::*;

use crate::BackendEvent;

use super::util::{lock_cache, RetryMark};

/// One message's media-reupload ask: the addressing the
/// media-retry flow needs, owned so a batch can hold it while
/// its caller waits. Built by the session's retry path from
/// the same inputs the single request used before batching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ReuploadAsk {
    pub chat_jid: String,
    pub message_id: String,
    pub mark: RetryMark,
    pub media_key: Vec<u8>,
}

/// The per-item outcome rule, unchanged from the single
/// request era: only a success answer carrying a non-empty
/// fresh CDN path recovers the item; every other answer (a
/// non-success result, a rejected or timed-out flow, an empty
/// path) leaves that item unrecovered, exactly as the single
/// `request` reported it.
fn reupload_outcome(
    result: Result<
        whatsapp_rust::features::MediaRetryResult,
        whatsapp_rust::features::MediaReuploadError,
    >,
) -> Option<String> {
    use whatsapp_rust::features::MediaRetryResult;
    match result {
        Ok(MediaRetryResult::Success { direct_path, .. }) if !direct_path.is_empty() => {
            Some(direct_path)
        }
        _ => None,
    }
}

/// Runs a batch of reupload asks and answers one outcome per
/// ask, in ask order. The seam the batcher runs against: the
/// real executor wraps the protocol client, tests substitute
/// a fake, and both honour the same contract (one slot per
/// ask, a failed item never changes another item's slot).
pub(super) trait ReuploadExecutor: Send + Sync {
    fn reupload_many<'a>(
        &'a self,
        asks: &'a [ReuploadAsk],
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Vec<Option<String>>> + Send + 'a>>;
}

/// The real executor: validates each ask's addressing the way
/// the single request did (an unparseable ask keeps its slot
/// and answers `None` without reaching the wire), then sends
/// the valid asks through the library's batch entry point,
/// which preserves input order and cardinality, dedups
/// identical wire IDs across the whole batch, and bounds its
/// own concurrency.
pub(super) struct ClientReuploadExecutor {
    client: std::sync::Arc<whatsapp_rust::Client>,
}

impl ClientReuploadExecutor {
    pub(super) fn new(client: std::sync::Arc<whatsapp_rust::Client>) -> Self {
        Self { client }
    }
}

/// One ask with its addressing parsed, held while the batch's
/// requests borrow it.
struct PreparedReupload {
    chat: Jid,
    sender: Option<Jid>,
    id: whatsapp_rust::MessageId,
    from_me: bool,
    key: [u8; 32],
}

fn prepare_reupload(ask: &ReuploadAsk) -> Option<PreparedReupload> {
    use whatsapp_rust::MessageId;
    let key: [u8; 32] = ask.media_key.as_slice().try_into().ok()?;
    let chat: Jid = ask.chat_jid.parse().ok()?;
    let sender: Option<Jid> = match &ask.mark.sender_jid {
        Some(jid) => Some(jid.parse().ok()?),
        None => None,
    };
    let id = MessageId::new(ask.message_id.as_str()).ok()?;
    Some(PreparedReupload { chat, sender, id, from_me: ask.mark.from_me, key })
}

impl ReuploadExecutor for ClientReuploadExecutor {
    fn reupload_many<'a>(
        &'a self,
        asks: &'a [ReuploadAsk],
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Vec<Option<String>>> + Send + 'a>> {
        Box::pin(async move {
            use whatsapp_rust::features::MediaReuploadRequest;
            use whatsapp_rust::MessageRef;
            let prepared: Vec<Option<PreparedReupload>> =
                asks.iter().map(prepare_reupload).collect();
            let mut slots: Vec<Option<usize>> = Vec::with_capacity(asks.len());
            let mut requests: Vec<MediaReuploadRequest<'_>> = Vec::new();
            for item in prepared.iter() {
                match item {
                    Some(item) => match MessageRef::new(
                        &item.chat,
                        item.id.clone(),
                        item.sender.as_ref(),
                        item.from_me,
                    ) {
                        Ok(target) => {
                            slots.push(Some(requests.len()));
                            requests.push(MediaReuploadRequest { target, media_key: &item.key });
                        }
                        Err(_) => slots.push(None),
                    },
                    None => slots.push(None),
                }
            }
            let results = self.client.media_reupload().request_many(&requests).await;
            assemble_reupload_outcomes(slots, results)
        })
    }
}

/// Maps a batch's wire results back to one outcome per ask:
/// `slots` holds, per ask, the index of its wire request (or
/// `None` for an ask that never reached the wire). Every ask
/// gets exactly one slot in the answer, in ask order, so an
/// invalid or failed item surfaces as its own `None` and
/// never shifts or swallows a neighbour's outcome.
fn assemble_reupload_outcomes(
    slots: Vec<Option<usize>>,
    results: Vec<
        Result<
            whatsapp_rust::features::MediaRetryResult,
            whatsapp_rust::features::MediaReuploadError,
        >,
    >,
) -> Vec<Option<String>> {
    slots
        .into_iter()
        .map(|slot| slot.and_then(|i| results.get(i).cloned()).and_then(reupload_outcome))
        .collect()
}

/// How long a reupload ask waits for contemporaries before
/// its batch is sent. Failed downloads surface together in
/// practice (opening a chat issues one fetch per visible
/// message from the same render pass, and an expired CDN
/// object fails each of them within moments), so a short
/// window gathers a genuine burst into one batch; against a
/// recovery flow whose own timeout is thirty seconds per
/// phase, the wait is noise, and a lone ask simply rides a
/// batch of one with its outcome unchanged.
pub(super) const REUPLOAD_COALESCE_WINDOW: std::time::Duration =
    std::time::Duration::from_millis(100);

struct ReuploadBatchState {
    pending: Vec<(ReuploadAsk, tokio::sync::oneshot::Sender<Option<String>>)>,
    flush_scheduled: bool,
}

/// Coalesces media-reupload asks that arrive together into
/// one batch run through a [`ReuploadExecutor`], and returns
/// each ask's own outcome to its waiter: a batch never merges
/// outcomes, so one item's failure cannot drop, delay beyond
/// the batch, or masquerade as another item's result. Asks
/// arriving while a batch is in flight form the next batch.
pub(super) struct ReuploadBatcher {
    executor: std::sync::Arc<dyn ReuploadExecutor>,
    state: std::sync::Mutex<ReuploadBatchState>,
}

impl ReuploadBatcher {
    pub(super) fn new(executor: std::sync::Arc<dyn ReuploadExecutor>) -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self {
            executor,
            state: std::sync::Mutex::new(ReuploadBatchState {
                pending: Vec::new(),
                flush_scheduled: false,
            }),
        })
    }

    /// Asks for one message's re-upload and waits for that
    /// message's own outcome: the fresh CDN path, or `None`
    /// when the recovery is unavailable, exactly the single
    /// request's answer. A waiter that goes away (its fetch
    /// task was dropped) does not affect the batch.
    pub(super) async fn request(self: &std::sync::Arc<Self>, ask: ReuploadAsk) -> Option<String> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let schedule = {
            let mut state = lock_cache(&self.state);
            state.pending.push((ask, tx));
            if state.flush_scheduled {
                false
            } else {
                state.flush_scheduled = true;
                true
            }
        };
        if schedule {
            let batcher = self.clone();
            tokio::spawn(async move { batcher.flush_loop().await });
        }
        rx.await.unwrap_or(None)
    }

    async fn flush_loop(&self) {
        loop {
            tokio::time::sleep(REUPLOAD_COALESCE_WINDOW).await;
            let batch = {
                let mut state = lock_cache(&self.state);
                if state.pending.is_empty() {
                    state.flush_scheduled = false;
                    return;
                }
                std::mem::take(&mut state.pending)
            };
            let (asks, waiters): (Vec<ReuploadAsk>, Vec<_>) = batch.into_iter().unzip();
            let results = self.executor.reupload_many(&asks).await;
            // The executor contract is one slot per ask; a
            // short answer still settles every waiter with
            // `None` rather than stranding it.
            for (index, waiter) in waiters.into_iter().enumerate() {
                let _ = waiter.send(results.get(index).cloned().unwrap_or(None));
            }
        }
    }
}

/// One media-retry recovery for a media fetch or download
/// that already failed: asks the message author's device to
/// re-upload the media (the protocol's media-retry flow),
/// reports the fresh CDN path so the app can persist it with
/// the archived reference, and returns it for the caller's
/// second attempt. `None` when the recovery is unavailable
/// (the message's addressing is unknown this session, or the
/// flow did not answer with a fresh path): the original
/// failure stands either way.
pub(super) async fn media_retry_path(
    events: &crate::EventSink,
    targets: &super::util::RetryTargets,
    reuploads: &std::sync::Arc<ReuploadBatcher>,
    chat_jid: &str,
    message_id: &str,
    fields: &super::util::MediaRefFields,
) -> Option<String> {
    let mark = lock_cache(targets).0.get(&(chat_jid.to_owned(), message_id.to_owned())).cloned()?;
    // The ask rides the session's reupload batcher: asks from
    // fetches that failed together (the usual shape when a
    // chat full of expired media opens) are sent as one batch
    // through the library's `request_many`, and this message's
    // own outcome comes back here, unchanged.
    let direct_path = reuploads
        .request(ReuploadAsk {
            chat_jid: chat_jid.to_owned(),
            message_id: message_id.to_owned(),
            mark,
            media_key: fields.media_key.clone(),
        })
        .await?;
    events.emit(BackendEvent::MediaRefreshed {
        chat_jid: chat_jid.to_owned(),
        message_id: message_id.to_owned(),
        direct_path: direct_path.clone(),
    });
    Some(direct_path)
}

/// The in-memory second attempt after [`media_retry_path`].
pub(super) async fn retry_fetch_bytes(
    client: &whatsapp_rust::Client,
    events: &crate::EventSink,
    targets: &super::util::RetryTargets,
    reuploads: &std::sync::Arc<ReuploadBatcher>,
    chat_jid: &str,
    message_id: &str,
    fields: &super::util::MediaRefFields,
) -> Option<Vec<u8>> {
    let direct_path =
        media_retry_path(events, targets, reuploads, chat_jid, message_id, fields).await?;
    super::util::fetch_media_by_fields(client, &fields.with_direct_path(direct_path)).await.ok()
}

/// The to-file second attempt after [`media_retry_path`].
#[allow(clippy::too_many_arguments)]
pub(super) async fn retry_download_file(
    client: &whatsapp_rust::Client,
    events: &crate::EventSink,
    targets: &super::util::RetryTargets,
    reuploads: &std::sync::Arc<ReuploadBatcher>,
    chat_jid: &str,
    message_id: &str,
    fields: &super::util::MediaRefFields,
    dir: &std::path::Path,
    stem: &str,
    ext: &str,
) -> Option<std::path::PathBuf> {
    let direct_path =
        media_retry_path(events, targets, reuploads, chat_jid, message_id, fields).await?;
    super::util::download_fields_to_file(
        client,
        &fields.with_direct_path(direct_path),
        dir,
        stem,
        ext,
    )
    .await
    .ok()
}
#[cfg(test)]
mod tests {
    use super::*;

    /// One reupload ask for the batcher tests, addressed the
    /// way a DM media message from a contact is.
    fn reupload_ask(message_id: &str) -> ReuploadAsk {
        ReuploadAsk {
            chat_jid: "6281234567890@s.whatsapp.net".to_owned(),
            message_id: message_id.to_owned(),
            mark: RetryMark { from_me: false, sender_jid: None },
            media_key: vec![7u8; 32],
        }
    }

    /// The fake reupload executor the batch contract is tested
    /// against: records every batch it is handed and answers
    /// each ask with a fresh path named after it, except the
    /// asks scripted to fail, which answer `None` in their own
    /// slot.
    struct FakeReuploadExecutor {
        batches: std::sync::Mutex<Vec<Vec<String>>>,
        failing: std::collections::HashSet<String>,
    }

    impl FakeReuploadExecutor {
        fn new(failing: &[&str]) -> std::sync::Arc<Self> {
            std::sync::Arc::new(Self {
                batches: std::sync::Mutex::new(Vec::new()),
                failing: failing.iter().map(|id| id.to_string()).collect(),
            })
        }

        fn batches(&self) -> Vec<Vec<String>> {
            lock_cache(&self.batches).clone()
        }
    }

    impl ReuploadExecutor for FakeReuploadExecutor {
        fn reupload_many<'a>(
            &'a self,
            asks: &'a [ReuploadAsk],
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Vec<Option<String>>> + Send + 'a>>
        {
            Box::pin(async move {
                lock_cache(&self.batches)
                    .push(asks.iter().map(|ask| ask.message_id.clone()).collect());
                asks.iter()
                    .map(|ask| {
                        if self.failing.contains(&ask.message_id) {
                            None
                        } else {
                            Some(format!("/fresh/{}", ask.message_id))
                        }
                    })
                    .collect()
            })
        }
    }

    fn reupload_test_runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime builds")
    }

    /// The per-item outcome rule: a success with a fresh path
    /// recovers, everything else does not, and the rule is
    /// applied per result, never per batch.
    #[test]
    fn reupload_outcome_maps_each_result_independently() {
        use whatsapp_rust::features::{MediaRetryResult, MediaReuploadError, MediaReuploadPhase};
        assert_eq!(
            reupload_outcome(Ok(MediaRetryResult::Success {
                direct_path: "/v/fresh".to_owned(),
                message_secret: None
            })),
            Some("/v/fresh".to_owned())
        );
        assert_eq!(
            reupload_outcome(Ok(MediaRetryResult::Success {
                direct_path: String::new(),
                message_secret: None
            })),
            None,
            "an empty fresh path recovers nothing, as the single request treated it"
        );
        assert_eq!(reupload_outcome(Ok(MediaRetryResult::NotFound)), None);
        assert_eq!(reupload_outcome(Ok(MediaRetryResult::GeneralError)), None);
        assert_eq!(reupload_outcome(Ok(MediaRetryResult::DecryptionError)), None);
        assert_eq!(reupload_outcome(Err(MediaReuploadError::NotLoggedIn)), None);
        assert_eq!(
            reupload_outcome(Err(MediaReuploadError::Timeout {
                phase: MediaReuploadPhase::Notification,
            })),
            None
        );
    }

    /// Batch results land back in ask order through the slot
    /// map: an ask that never reached the wire and an ask whose
    /// wire result failed each keep their own `None`, and the
    /// surviving ask's path is neither shifted nor dropped.
    #[test]
    fn reupload_batch_outcomes_stay_in_their_own_slots() {
        use whatsapp_rust::features::{MediaRetryResult, MediaReuploadError};
        let outcomes = assemble_reupload_outcomes(
            vec![Some(0), None, Some(1), Some(2)],
            vec![
                Ok(MediaRetryResult::Success {
                    direct_path: "/v/a".to_owned(),
                    message_secret: None,
                }),
                Err(MediaReuploadError::NotLoggedIn),
                Ok(MediaRetryResult::Success {
                    direct_path: "/v/d".to_owned(),
                    message_secret: None,
                }),
            ],
        );
        assert_eq!(outcomes, vec![Some("/v/a".to_owned()), None, None, Some("/v/d".to_owned())]);
    }

    /// Ask validation is per item: a malformed ask is refused
    /// on its own and a well-formed neighbour still prepares.
    #[test]
    fn reupload_prepare_refuses_only_the_malformed_ask() {
        assert!(prepare_reupload(&reupload_ask("m1")).is_some());
        let mut bad_chat = reupload_ask("m2");
        bad_chat.chat_jid = "not a jid".to_owned();
        assert!(prepare_reupload(&bad_chat).is_none());
        let mut short_key = reupload_ask("m3");
        short_key.media_key = vec![7u8; 16];
        assert!(prepare_reupload(&short_key).is_none());
        let mut bad_sender = reupload_ask("m4");
        bad_sender.mark.sender_jid = Some("not a jid".to_owned());
        assert!(prepare_reupload(&bad_sender).is_none());
    }

    /// Asks that arrive together ride one batch, and each
    /// waiter receives its own outcome: the middle ask's
    /// failure neither drops nor delays the other two.
    #[test]
    fn concurrent_reupload_asks_coalesce_with_per_item_outcomes() {
        let fake = FakeReuploadExecutor::new(&["m2"]);
        let batcher = ReuploadBatcher::new(fake.clone());
        let outcomes = reupload_test_runtime().block_on(async move {
            let mut handles = Vec::new();
            for id in ["m1", "m2", "m3"] {
                let batcher = batcher.clone();
                handles.push(tokio::spawn(async move { batcher.request(reupload_ask(id)).await }));
            }
            let mut outcomes = Vec::new();
            for handle in handles {
                outcomes.push(handle.await.expect("ask task completes"));
            }
            outcomes
        });
        assert_eq!(
            outcomes,
            vec![Some("/fresh/m1".to_owned()), None, Some("/fresh/m3".to_owned())]
        );
        let batches = fake.batches();
        assert_eq!(batches.len(), 1, "one batch for the whole burst: {batches:?}");
        let mut ids = batches[0].clone();
        ids.sort();
        assert_eq!(ids, vec!["m1", "m2", "m3"]);
    }

    /// A batch where half the items fail still recovers the
    /// other half, item by item.
    #[test]
    fn partial_failure_inside_a_reupload_batch_recovers_the_rest() {
        let fake = FakeReuploadExecutor::new(&["m2", "m4"]);
        let batcher = ReuploadBatcher::new(fake.clone());
        let outcomes = reupload_test_runtime().block_on(async move {
            let mut handles = Vec::new();
            for id in ["m1", "m2", "m3", "m4"] {
                let batcher = batcher.clone();
                handles.push(tokio::spawn(async move { batcher.request(reupload_ask(id)).await }));
            }
            let mut outcomes = Vec::new();
            for handle in handles {
                outcomes.push(handle.await.expect("ask task completes"));
            }
            outcomes
        });
        assert_eq!(
            outcomes,
            vec![Some("/fresh/m1".to_owned()), None, Some("/fresh/m3".to_owned()), None,]
        );
        assert_eq!(fake.batches().len(), 1);
    }

    /// Asks separated by a completed batch do not merge into
    /// it: a lone recovery still works, as its own batch of
    /// one, with the single request's outcome.
    #[test]
    fn reupload_asks_after_a_flush_form_the_next_batch() {
        let fake = FakeReuploadExecutor::new(&[]);
        let batcher = ReuploadBatcher::new(fake.clone());
        let outcomes = reupload_test_runtime().block_on(async move {
            let first = batcher.request(reupload_ask("m1")).await;
            let second = batcher.request(reupload_ask("m2")).await;
            (first, second)
        });
        assert_eq!(outcomes, (Some("/fresh/m1".to_owned()), Some("/fresh/m2".to_owned())));
        assert_eq!(fake.batches(), vec![vec!["m1".to_owned()], vec!["m2".to_owned()]]);
    }

    /// An executor that answers short of the contract still
    /// settles its waiters (with `None`) instead of stranding
    /// them on a channel that never fires.
    #[test]
    fn reupload_short_executor_answer_settles_waiters_with_none() {
        struct ShortExecutor;
        impl ReuploadExecutor for ShortExecutor {
            fn reupload_many<'a>(
                &'a self,
                _asks: &'a [ReuploadAsk],
            ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Vec<Option<String>>> + Send + 'a>>
            {
                Box::pin(async move { Vec::new() })
            }
        }
        let batcher = ReuploadBatcher::new(std::sync::Arc::new(ShortExecutor));
        let outcome = reupload_test_runtime()
            .block_on(async move { batcher.request(reupload_ask("m1")).await });
        assert_eq!(outcome, None);
    }
}
