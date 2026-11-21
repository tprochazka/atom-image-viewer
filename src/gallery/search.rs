//! Latest-only CPU filename filtering over the complete immutable folder snapshot.
use eframe::egui;
use std::{
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};
struct Request {
    token: u64,
    paths: Arc<Vec<PathBuf>>,
    query: String,
}
#[derive(Default)]
struct State {
    pending: Option<Request>,
    ready: Option<(u64, Arc<Vec<usize>>)>,
    stopped: bool,
}
pub(super) struct Worker {
    shared: Arc<(Mutex<State>, Condvar)>,
    generation: Arc<AtomicU64>,
}
impl Worker {
    pub fn new(ctx: egui::Context) -> Self {
        let shared = Arc::new((Mutex::new(State::default()), Condvar::new()));
        let generation = Arc::new(AtomicU64::new(0));
        let worker = shared.clone();
        let current = generation.clone();
        std::thread::Builder::new()
            .name("gallery-filename-search".into())
            .spawn(move || {
                loop {
                    let request = {
                        let Ok(mut state) = worker.0.lock() else {
                            return;
                        };
                        while state.pending.is_none() && !state.stopped {
                            let Ok(next) = worker.1.wait(state) else {
                                return;
                            };
                            state = next;
                        }
                        if state.stopped {
                            return;
                        }
                        state.pending.take().unwrap()
                    };
                    let Some(positions) = filter(&request.paths, &request.query, || {
                        current.load(Ordering::Acquire) != request.token
                    }) else {
                        continue;
                    };
                    let Ok(mut state) = worker.0.lock() else {
                        return;
                    };
                    if !state.stopped && current.load(Ordering::Acquire) == request.token {
                        state.ready = Some((request.token, Arc::new(positions)));
                        ctx.request_repaint();
                    }
                }
            })
            .expect("filename search worker");
        Self { shared, generation }
    }
    pub fn submit(&self, paths: Arc<Vec<PathBuf>>, query: String) -> u64 {
        let token = self
            .generation
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1);
        if let Ok(mut state) = self.shared.0.lock() {
            state.pending = Some(Request {
                token,
                paths,
                query,
            });
            state.ready = None;
            self.shared.1.notify_one();
        }
        token
    }
    pub fn cancel(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut state) = self.shared.0.lock() {
            state.pending = None;
            state.ready = None;
        }
    }
    pub fn poll(&self) -> Option<(u64, Arc<Vec<usize>>)> {
        self.shared.0.lock().ok()?.ready.take()
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.cancel();
        if let Ok(mut state) = self.shared.0.lock() {
            state.stopped = true;
            self.shared.1.notify_one();
        }
    }
}
fn fold_character(character: char) -> std::char::ToLowercase {
    // Both forms of Greek sigma compare equally, including at the end of words.
    let normalized = if character == 'ς' { 'σ' } else { character };
    normalized.to_lowercase()
}

fn fold(text: &str) -> String {
    text.chars().flat_map(fold_character).collect()
}

fn filter(paths: &[PathBuf], query: &str, cancelled: impl Fn() -> bool) -> Option<Vec<usize>> {
    let query = fold(query.trim());
    let mut positions = Vec::new();
    for (index, path) in paths.iter().enumerate() {
        if index % 256 == 0 && cancelled() {
            return None;
        }
        let name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy();
        if fold(&name).contains(&query) {
            positions.push(index);
        }
    }
    if cancelled() { None } else { Some(positions) }
}
/// Map lowercased matches back to valid original UTF-8 ranges (including expanding lowercase).
pub(super) fn matches(name: &str, query: &str) -> Vec<std::ops::Range<usize>> {
    let query = fold(query.trim());
    if query.is_empty() {
        return Vec::new();
    }
    let mut lower = String::new();
    let mut map = Vec::new();
    for (start, ch) in name.char_indices() {
        let end = start + ch.len_utf8();
        for folded in fold_character(ch) {
            for _ in 0..folded.len_utf8() {
                map.push(start..end);
            }
            lower.push(folded);
        }
    }
    let mut result: Vec<std::ops::Range<usize>> = Vec::new();
    for (start, _) in lower.match_indices(&query) {
        let range = map[start].start..map[start + query.len() - 1].end;
        if let Some(previous) = result.last_mut()
            && previous.end >= range.start
        {
            previous.end = range.end;
        } else {
            result.push(range);
        }
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn searches_complete_source_preserves_positions_and_unicode_case() {
        let paths: Vec<_> = (0..2000)
            .map(|i| PathBuf::from(format!("folder/{i}.jpg")))
            .chain([PathBuf::from("root/child/ŽLUŤOUČKÝ.JPG")])
            .collect();
        assert_eq!(filter(&paths, "žluťoučký", || false), Some(vec![2000]));
        assert_eq!(filter(&paths, "", || false).unwrap().len(), paths.len());
        assert_eq!(filter(&paths, "no match", || false), Some(vec![]));
        assert_eq!(filter(&paths, "jpg", || true), None);
    }
    #[test]
    fn final_sigma_filter_and_highlight_use_the_same_ranges() {
        let name = "ΟΣ.jpg";
        assert_eq!(
            filter(&[PathBuf::from(name)], "ος", || false),
            Some(vec![0])
        );
        assert_eq!(&name[matches(name, "ος")[0].clone()], "ΟΣ");
    }

    #[test]
    fn highlight_ranges_are_original_unicode_boundaries() {
        let name = "İmage ŽLUŤOUČKÝ.jpg";
        for range in matches(name, "žluťoučký") {
            assert_eq!(&name[range], "ŽLUŤOUČKÝ");
        }
        assert_eq!(matches(name, "i"), vec![0..2]);
    }
    #[test]
    fn latest_query_wins_and_pending_storage_is_one_slot() {
        let worker = Worker::new(egui::Context::default());
        let paths = Arc::new(vec![PathBuf::from("one.jpg"), PathBuf::from("two.jpg")]);
        for _ in 0..100 {
            worker.submit(paths.clone(), "one".into());
        }
        let token = worker.submit(paths, "two".into());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            if let Some((id, positions)) = worker.poll()
                && id == token
            {
                assert_eq!(&*positions, &[1]);
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        worker.cancel();
        assert!(worker.poll().is_none());
    }
}
