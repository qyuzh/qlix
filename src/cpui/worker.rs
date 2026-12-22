//! Background search worker for the CPUI launcher backend.

use std::{path::PathBuf, sync::Arc, time::Duration};

use cpui::Waker;

use crate::{
    domain::{event::AppEvent, model::IndexStatus},
    services::{app_registry::AppRegistry, search::SearchService},
    storage::db::IndexDatabase,
};

/// Debounce interval that coalesces rapid query edits before searching.
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(40);

/// A query sent from the CPUI thread to the background search worker.
pub(super) struct SearchRequest {
    /// Query generation used to reject stale results.
    pub(super) generation: u64,
    /// Raw UTF-8 query text.
    pub(super) query: String,
}

/// Channel endpoints used by the CPUI thread to talk to its search worker.
pub(super) struct WorkerHandle {
    /// Sender for search requests.
    pub(super) commands: flume::Sender<SearchRequest>,
    /// Receiver for search and index events.
    pub(super) events: flume::Receiver<AppEvent>,
}

/// Runs the background Tokio worker that owns SQLite and desktop-app discovery.
pub(super) fn run_search_worker(
    index_path: PathBuf,
    max_results: usize,
    requests: flume::Receiver<SearchRequest>,
    events: flume::Sender<AppEvent>,
    waker: Waker,
) {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            send_worker_event(
                &events,
                &waker,
                AppEvent::IndexStatus(IndexStatus::Error(format!(
                    "cannot build search runtime: {error}"
                ))),
            );
            return;
        }
    };

    runtime.block_on(async move {
        let database = match IndexDatabase::open(&index_path).await {
            Ok(database) => database,
            Err(error) => {
                send_worker_event(
                    &events,
                    &waker,
                    AppEvent::IndexStatus(IndexStatus::Error(format!(
                        "cannot open file index: {error}"
                    ))),
                );
                return;
            }
        };

        match database.count().await {
            Ok(entries) => {
                send_worker_event(
                    &events,
                    &waker,
                    AppEvent::IndexStatus(IndexStatus::Ready { entries }),
                );
            }
            Err(error) => {
                send_worker_event(
                    &events,
                    &waker,
                    AppEvent::IndexStatus(IndexStatus::Error(format!(
                        "cannot count indexed files: {error}"
                    ))),
                );
                return;
            }
        }

        let registry = Arc::new(AppRegistry::discover());
        let search = SearchService::new(registry, database, max_results);

        let Ok(mut latest) = requests.recv_async().await else {
            return;
        };

        loop {
            let mut deadline = tokio::time::Instant::now() + SEARCH_DEBOUNCE;
            loop {
                tokio::select! {
                    () = tokio::time::sleep_until(deadline) => break,
                    request = requests.recv_async() => {
                        match request {
                            Ok(request) => {
                                latest = request;
                                deadline = tokio::time::Instant::now() + SEARCH_DEBOUNCE;
                            }
                            Err(_) => return,
                        }
                    }
                }
            }

            while let Ok(request) = requests.try_recv() {
                latest = request;
            }

            if !latest.query.trim().is_empty() {
                let event = match search.search(&latest.query).await {
                    Ok(results) => AppEvent::SearchCompleted {
                        generation: latest.generation,
                        results,
                    },
                    Err(error) => AppEvent::SearchFailed {
                        generation: latest.generation,
                        message: error.to_string(),
                    },
                };
                send_worker_event(&events, &waker, event);
            }

            let Ok(next) = requests.recv_async().await else {
                return;
            };
            latest = next;
        }
    });
}

/// Sends a worker event and wakes CPUI so the UI thread applies it.
fn send_worker_event(events: &flume::Sender<AppEvent>, waker: &Waker, event: AppEvent) {
    if events.send(event).is_ok() {
        waker.wake();
    }
}
