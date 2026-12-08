//! The RAG index: [`CaveVectorIndex`], one embedding per passage of every
//! note ([`Markdown::passages`]), computed locally with fastembed, and
//! searched by cosine similarity ([`CaveVectorIndex::search_passages`])
//! for `semantic_search` and Ask mode's note context.
//!
//! The embeddings are kept in `.granit/embeddings.bin` (a versioned header,
//! then an rkyv archive), read back when the index is built and discarded
//! when its version or model differs. [`CaveVectorIndex::rebuild`] compares
//! each note's mtime with the cached one and embeds only the new or changed
//! notes, so a cave that changed while the app was closed catches up there.
//! While the app runs, a note's change is a debounced update
//! ([`CaveVectorIndex::schedule_note_update`], coalesced over
//! `EMBED_UPDATE_HOLDOFF`) and its removal is spawned at once
//! ([`CaveVectorIndex::schedule_note_removal`]), both on the runtime the
//! index was built on, so a host thread outside it can call them. An index
//! that is replaced (another cave, another RAG config) is
//! [`cancel`](CaveVectorIndex::cancel)led, and a rebuild in flight stops
//! between chunks instead of racing its successor on the cache file.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use log::{debug, info, warn};
use parking_lot::Mutex;
use tokio::sync::RwLock;

use crate::cave::CaveError;
use crate::markdown::{Markdown, Passage};
use crate::state::{with_shared_cave, SharedCave};

/// Why the semantic search index could not be built, updated or searched.
#[derive(Debug, thiserror::Error)]
pub enum VectorIndexError {
    #[error("a search index file could not be read or written: {0}")]
    Io(#[from] std::io::Error),
    /// A file of the embedding model shipped with the app is missing or
    /// unreadable.
    #[error("the bundled embedding model's {file} could not be read: {source}")]
    BundledModel {
        file: &'static str,
        #[source]
        source: std::io::Error,
    },
    /// The background work of the index stopped before it finished (a
    /// panic, or the runtime shutting down).
    #[error("the search index's background work stopped: {0}")]
    Join(#[from] tokio::task::JoinError),
    /// The index was built outside a tokio runtime, which its debounced
    /// updates need.
    #[error("the search index needs a tokio runtime: {0}")]
    NoRuntime(#[from] tokio::runtime::TryCurrentError),
    #[error("the embedding model failed: {0}")]
    Model(#[from] fastembed::Error),
    #[error("the embedding model returned no vector")]
    NoVector,
    #[error("unknown embedding model: {0}")]
    UnknownModel(String),
    #[error("no cave is open")]
    NoCaveOpen,
    #[error("reading the cave failed: {0}")]
    Cave(#[from] CaveError),
    #[error("the embedding cache could not be used: {0}")]
    Cache(#[from] CacheError),
}

/// Why `.granit/embeddings.bin` cannot be read back or written.
#[derive(Debug, thiserror::Error)]
pub enum CacheError {
    #[error("it predates the passage index")]
    NoHeader,
    #[error("its format version is {0}, not {CACHE_VERSION}")]
    Version(u32),
    #[error("it is corrupt: {0}")]
    Corrupt(#[source] rkyv::rancor::Error),
    #[error("it could not be encoded: {0}")]
    Encode(#[source] rkyv::rancor::Error),
}

/// The first bytes of `.granit/embeddings.bin`, before the version.
const CACHE_MAGIC: &[u8; 12] = b"granit-embed";

/// The cache format written after [`CACHE_MAGIC`] (a little-endian `u32`).
/// Version 1 had no header and one vector per note; a file of any other
/// version (or without the header) is discarded and the cave re-embedded.
const CACHE_VERSION: u32 = 2;

/// The header's length: the magic and the version, which keeps the rkyv
/// archive after it 16-byte aligned.
const CACHE_HEADER_LEN: usize = 16;

/// On-disk cache format for persisted embeddings (after the header).
#[derive(rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
struct EmbeddingCache {
    model_name: String,
    notes: Vec<CachedNote>,
}

/// One note's passages, embedded at the note's mtime.
#[derive(rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
struct CachedNote {
    slug: String,
    mtime_secs: i64,
    mtime_nanos: u32,
    passages: Vec<CachedPassage>,
}

#[derive(rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
struct CachedPassage {
    heading_path: Vec<String>,
    /// 0-based body lines, end exclusive.
    first_line: u32,
    end_line: u32,
    text: String,
    vector: Vec<f32>,
}

/// In-memory entry for a single note: all its passages, replaced together.
struct NoteEntry {
    mtime: SystemTime,
    passages: Vec<IndexedPassage>,
}

struct IndexedPassage {
    passage: Passage,
    vector: Vec<f32>,
}

/// A passage found by [`CaveVectorIndex::search_passages`].
#[derive(Clone, Debug, PartialEq)]
pub struct PassageMatch {
    pub slug: String,
    /// The headings the passage lies under, outermost first.
    pub heading_path: Vec<String>,
    /// The passage's first body line, 1-based (`read_note`'s `offset`).
    pub line: usize,
    /// How many body lines it spans (`read_note`'s `limit`).
    pub line_count: usize,
    /// The passage's text as it was embedded (without the title prefix).
    pub text: String,
    /// Cosine similarity in [-1, 1]; higher is more similar.
    pub score: f64,
}

/// Shared, cloneable vector index over cave notes, one vector per passage
/// ([`Markdown::passages`]).
///
/// Wraps an `Arc<Inner>` so it can be held in `CoreState` and passed to the
/// agent builder. Uses fastembed for local CPU-based embeddings.
#[derive(Clone)]
pub struct CaveVectorIndex {
    inner: Arc<CaveVectorIndexInner>,
}

struct CaveVectorIndexInner {
    model: Arc<Mutex<fastembed::TextEmbedding>>,
    model_name: String,
    entries: RwLock<HashMap<String, NoteEntry>>,
    cave: SharedCave,
    cache_path: PathBuf,
    /// Set when this index has been replaced (cave switch, RAG config
    /// change). An in-flight [`rebuild`] checks it between embedding chunks
    /// and aborts instead of racing the successor on the cache file.
    cancelled: std::sync::atomic::AtomicBool,
    /// Slugs with pending (debounced) embedding updates; drained by the
    /// flush task armed via [`CaveVectorIndex::schedule_note_update`].
    pending_updates: Mutex<HashSet<String>>,
    /// Whether a flush task is currently armed for `pending_updates`.
    flush_armed: std::sync::atomic::AtomicBool,
    /// The tokio runtime the index was built on. Flush tasks are spawned on
    /// it, so [`CaveVectorIndex::schedule_note_update`] also works from host
    /// threads outside the runtime (e.g. synchronous UI command handlers).
    runtime: tokio::runtime::Handle,
    /// How long a debounced update waits ([`EMBED_UPDATE_HOLDOFF`]; tests
    /// shorten it).
    update_holdoff: Duration,
}

/// Holdoff between a note mutation and the embedding update. Saves arriving
/// while the flush is armed coalesce into the same pass, so continuous
/// editing (debounced autosave) costs at most one re-embed per holdoff
/// instead of one per save. A missed update (e.g. app quit before the
/// flush) is repaired by the mtime-based [`CaveVectorIndex::rebuild`] on
/// the next cave open.
const EMBED_UPDATE_HOLDOFF: Duration = Duration::from_secs(30);

impl CaveVectorIndex {
    /// Create a new vector index for the given cave, embedding with
    /// `model_name` (the config's `rag.embedding_model`), the default
    /// quantized model when `None`.
    ///
    /// When `bundled_model_dir` is `Some` and the model is the default
    /// quantized model, the ONNX + tokenizer files are loaded directly from
    /// that directory (shipped with the app). Otherwise the model is
    /// downloaded via HuggingFace Hub into `models_dir`.
    ///
    /// Loads cached embeddings from `.granit/embeddings.bin` if the file
    /// exists and the model name matches. Does **not** rebuild — call
    /// [`Self::rebuild`] afterwards (typically on a background task).
    ///
    /// Blocking (it loads the model and reads the cache): call it from a
    /// `spawn_blocking` closure, whose runtime debounced updates are then
    /// spawned on.
    pub fn new(
        cave: SharedCave,
        model_name: Option<&str>,
        models_dir: &Path,
        bundled_model_dir: Option<&Path>,
    ) -> Result<Self, VectorIndexError> {
        let model_name = model_name.unwrap_or(DEFAULT_EMBEDDING_MODEL);
        let runtime = tokio::runtime::Handle::try_current()?;
        let t0 = Instant::now();
        let model = match bundled_model_dir {
            Some(dir) if model_name == DEFAULT_EMBEDDING_MODEL => {
                info!("loading bundled embedding model from {}", dir.display());
                load_bundled_model(dir)?
            }
            _ => {
                info!("downloading embedding model {model_name} from HuggingFace");
                load_model_hf(model_name, models_dir)?
            }
        };
        info!("embedding model loaded in {:.1?}", t0.elapsed());

        // Only the cave's path is read, which needs no scan, so the cave is
        // locked directly rather than through `with_shared_cave`.
        let cache_path = {
            let guard = cave.lock();
            let cave_ref = guard.as_ref().ok_or(VectorIndexError::NoCaveOpen)?;
            cave_ref.path().join(".granit").join("embeddings.bin")
        };

        let entries = load_cache(&cache_path, model_name);
        debug!(
            "loaded cached embeddings of {} notes from {}",
            entries.len(),
            cache_path.display()
        );

        Ok(Self {
            inner: Arc::new(CaveVectorIndexInner {
                model: Arc::new(Mutex::new(model)),
                model_name: model_name.to_string(),
                entries: RwLock::new(entries),
                cave,
                cache_path,
                cancelled: std::sync::atomic::AtomicBool::new(false),
                pending_updates: Mutex::new(HashSet::new()),
                flush_armed: std::sync::atomic::AtomicBool::new(false),
                runtime,
                update_holdoff: EMBED_UPDATE_HOLDOFF,
            }),
        })
    }

    /// This fresh index with debounced updates waiting `holdoff` instead of
    /// [`EMBED_UPDATE_HOLDOFF`].
    #[cfg(test)]
    pub(crate) fn with_update_holdoff(mut self, holdoff: Duration) -> Self {
        Arc::get_mut(&mut self.inner)
            .expect("the holdoff is set before the index is shared")
            .update_holdoff = holdoff;
        self
    }

    /// Queue a debounced embedding update for `slug`.
    ///
    /// The first call arms a flush task that sleeps for 30 s (the holdoff),
    /// then embeds every slug queued in the
    /// meantime; repeated saves of the same note collapse into one update.
    pub fn schedule_note_update(&self, slug: String) {
        self.inner.pending_updates.lock().insert(slug);
        let already_armed = self
            .inner
            .flush_armed
            .swap(true, std::sync::atomic::Ordering::SeqCst);
        if already_armed {
            return;
        }
        let index = self.clone();
        self.inner.runtime.spawn(async move {
            tokio::time::sleep(index.inner.update_holdoff).await;
            // Disarm before draining: a save landing after the drain arms a
            // fresh flush instead of being silently dropped.
            index
                .inner
                .flush_armed
                .store(false, std::sync::atomic::Ordering::SeqCst);
            let slugs: Vec<String> = {
                let mut pending = index.inner.pending_updates.lock();
                pending.drain().collect()
            };
            for slug in slugs {
                index.update_note(&slug).await;
            }
        });
    }

    /// Drop the passages of `slug` (a deleted note, or a renamed note's old
    /// slug) on the index's runtime, without waiting for it.
    pub fn schedule_note_removal(&self, slug: String) {
        let index = self.clone();
        self.inner
            .runtime
            .spawn(async move { index.remove_note(&slug).await });
    }

    /// Mark this index as superseded, aborting any in-flight rebuild at the
    /// next chunk boundary.
    pub fn cancel(&self) {
        self.inner
            .cancelled
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    fn is_cancelled(&self) -> bool {
        self.inner
            .cancelled
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Rebuild the index: compare in-memory entries against the cave's current
    /// notes, re-embed any new or modified notes, and persist the cache.
    pub async fn rebuild(&self) -> Result<(), VectorIndexError> {
        let rebuild_start = Instant::now();

        // Snapshot cached entry mtimes so we can compare without holding the
        // async RwLock across the sync cave mutex.
        let cached_mtimes: HashMap<String, SystemTime> = {
            let entries = self.inner.entries.read().await;
            entries.iter().map(|(k, v)| (k.clone(), v.mtime)).collect()
        };

        // On a blocking thread: through `with_shared_cave` (so a cave not
        // scanned yet is scanned, not taken for empty), stat every note and
        // read the bodies of the new or changed ones under the cave lock,
        // then split them into passages after it is released (two markdown
        // passes per note add up over a whole cave). A superseded rebuild
        // stops between notes.
        let scanned = tokio::task::spawn_blocking({
            let index = self.clone();
            move || {
                let (current_slugs, bodies) = with_shared_cave(&index.inner.cave, |cave| {
                    let mut current_slugs = Vec::with_capacity(cave.note_paths().len());
                    let mut bodies = Vec::new();
                    for (slug, abs_path) in cave.note_paths() {
                        let mtime = file_mtime(abs_path);
                        current_slugs.push(slug.clone());
                        if cached_mtimes.get(slug) == Some(&mtime) {
                            continue;
                        }
                        match cave.read_note(slug) {
                            Ok(doc) => bodies.push((slug.clone(), mtime, doc.content)),
                            Err(e) => warn!("not embedding {slug}: failed to read note: {e}"),
                        }
                    }
                    Ok((current_slugs, bodies))
                })?;
                let mut split = Vec::with_capacity(bodies.len());
                for (slug, mtime, body) in bodies {
                    if index.is_cancelled() {
                        return Ok(None);
                    }
                    let passages = Markdown::body_only(&body).passages();
                    split.push((slug, mtime, passages));
                }
                Ok::<_, CaveError>(Some((current_slugs, split)))
            }
        })
        .await??;
        let Some((current_slugs, notes_to_embed)) = scanned else {
            info!("vector index rebuild cancelled (index superseded)");
            return Ok(());
        };

        let cached_count = current_slugs.len() - notes_to_embed.len();
        // Every passage to embed, as (note, passage) indexes into
        // `notes_to_embed` with the text the model reads.
        let jobs: Vec<(usize, usize, String)> = notes_to_embed
            .iter()
            .enumerate()
            .flat_map(|(note, (slug, _, passages))| {
                passages
                    .iter()
                    .enumerate()
                    .map(move |(ix, passage)| (note, ix, embedding_text(slug, passage)))
            })
            .collect();
        debug!(
            "rebuild: {} notes total, {} cached, {} to embed in {} passages",
            current_slugs.len(),
            cached_count,
            notes_to_embed.len(),
            jobs.len()
        );

        // Batch-embed on a blocking thread (fastembed is synchronous), in
        // chunks so memory stays bounded and a superseded rebuild can abort
        // between chunks instead of running to completion.
        let mut vectors: Vec<Vec<Option<Vec<f32>>>> = notes_to_embed
            .iter()
            .map(|(_, _, passages)| vec![None; passages.len()])
            .collect();
        for batch in jobs.chunks(EMBED_CHUNK_SIZE) {
            if self.is_cancelled() {
                info!("vector index rebuild cancelled (index superseded)");
                return Ok(());
            }
            let texts: Vec<String> = batch.iter().map(|(_, _, text)| text.clone()).collect();
            let embedded = self.embed_batch(texts).await?;
            for ((note, ix, _), vector) in batch.iter().zip(embedded) {
                vectors[*note][*ix] = Some(vector);
            }
        }

        // A cancelled rebuild must not touch the store or the cache file —
        // they now belong to the successor index.
        if self.is_cancelled() {
            info!("vector index rebuild cancelled (index superseded)");
            return Ok(());
        }

        // Update in-memory store.
        let note_count = current_slugs.len();
        let current_slugs: HashSet<String> = current_slugs.into_iter().collect();

        let passage_count = {
            let mut entries = self.inner.entries.write().await;

            // Remove entries for notes that no longer exist.
            entries.retain(|slug, _| current_slugs.contains(slug));

            // Replace each re-embedded note's passages together.
            for ((slug, mtime, passages), vectors) in notes_to_embed.into_iter().zip(vectors) {
                let passages = passages
                    .into_iter()
                    .zip(vectors)
                    .filter_map(|(passage, vector)| {
                        Some(IndexedPassage {
                            passage,
                            vector: vector?,
                        })
                    })
                    .collect();
                entries.insert(slug, NoteEntry { mtime, passages });
            }
            entries
                .values()
                .map(|note| note.passages.len())
                .sum::<usize>()
        };

        // Persist to disk.
        self.save_cache().await;

        info!(
            "vector index rebuilt in {:.1?} ({} notes, {} passages)",
            rebuild_start.elapsed(),
            note_count,
            passage_count
        );

        Ok(())
    }

    /// Embed `texts` in one blocking call (fastembed is synchronous). The
    /// texts are one batch: the default model's dynamic quantization does
    /// not allow fastembed's own batching.
    async fn embed_batch(&self, texts: Vec<String>) -> Result<Vec<Vec<f32>>, VectorIndexError> {
        let model = Arc::clone(&self.inner.model);
        Ok(tokio::task::spawn_blocking(move || model.lock().embed(texts, None)).await??)
    }

    /// Re-embed a single note after it has been saved or created.
    pub(crate) async fn update_note(&self, slug: &str) {
        if self.is_cancelled() {
            debug!("skipping embedding update for {slug}: index superseded");
            return;
        }
        // On a blocking thread: stat and read the note through
        // `with_shared_cave`, then split it after the cave lock is released.
        let read = tokio::task::spawn_blocking({
            let cave = Arc::clone(&self.inner.cave);
            let slug = slug.to_string();
            move || {
                let note = with_shared_cave(&cave, |cave| {
                    let Some(abs_path) = cave.note_paths().get(&slug) else {
                        return Ok(None);
                    };
                    let mtime = file_mtime(abs_path);
                    Ok(Some((mtime, cave.read_note(&slug)?.content)))
                })?;
                Ok::<_, CaveError>(
                    note.map(|(mtime, content)| (mtime, Markdown::body_only(&content).passages())),
                )
            }
        })
        .await;
        let (mtime, passages) = match read {
            Ok(Ok(Some(note))) => note,
            Ok(Ok(None)) => {
                debug!("skipping embedding update for {slug}: not in note index");
                return;
            }
            Ok(Err(CaveError::NoCaveOpen)) => {
                debug!("skipping embedding update for {slug}: no cave open");
                return;
            }
            Ok(Err(e)) => {
                warn!("skipping embedding update for {slug}: failed to read note: {e}");
                return;
            }
            Err(e) => {
                warn!("reading {slug} for embedding panicked: {e}");
                return;
            }
        };

        let mut indexed = Vec::with_capacity(passages.len());
        for batch in passages.chunks(EMBED_CHUNK_SIZE) {
            let texts = batch
                .iter()
                .map(|passage| embedding_text(slug, passage))
                .collect();
            let vectors = match self.embed_batch(texts).await {
                Ok(vectors) if vectors.len() == batch.len() => vectors,
                Ok(_) => {
                    warn!("embedding update for {slug} returned too few vectors");
                    return;
                }
                Err(e) => {
                    warn!("embedding update for {slug} failed: {e}");
                    return;
                }
            };
            indexed.extend(
                batch
                    .iter()
                    .cloned()
                    .zip(vectors)
                    .map(|(passage, vector)| IndexedPassage { passage, vector }),
            );
        }

        {
            let mut entries = self.inner.entries.write().await;
            entries.insert(
                slug.to_string(),
                NoteEntry {
                    mtime,
                    passages: indexed,
                },
            );
        }

        self.save_cache().await;
    }

    /// Remove the embedding for a deleted note.
    async fn remove_note(&self, slug: &str) {
        if self.is_cancelled() {
            debug!("skipping embedding removal for {slug}: index superseded");
            return;
        }
        {
            let mut entries = self.inner.entries.write().await;
            entries.remove(slug);
        }
        self.save_cache().await;
    }

    /// Embed a query and rank every passage of the cave against it: the
    /// best `n` passages, at most `per_note` of any one note (so one long
    /// note cannot fill the results), each scoring at least `threshold`
    /// when one is given. Best first.
    pub async fn search_passages(
        &self,
        query: &str,
        n: usize,
        per_note: usize,
        threshold: Option<f64>,
    ) -> Result<Vec<PassageMatch>, VectorIndexError> {
        let query_vec = self.embed_query(query).await?;
        let entries = self.inner.entries.read().await;
        let mut scored: Vec<(f64, &str, &Passage)> = entries
            .iter()
            .flat_map(|(slug, note)| {
                note.passages.iter().map(|indexed| {
                    (
                        cosine_similarity(&query_vec, &indexed.vector),
                        slug.as_str(),
                        &indexed.passage,
                    )
                })
            })
            .filter(|(score, _, _)| threshold.is_none_or(|min| *score >= min))
            .collect();
        scored.sort_by(|a, b| b.0.total_cmp(&a.0));

        let mut taken: HashMap<&str, usize> = HashMap::new();
        let mut out = Vec::new();
        for (score, slug, passage) in scored {
            if out.len() >= n {
                break;
            }
            let count = taken.entry(slug).or_default();
            if *count >= per_note {
                continue;
            }
            *count += 1;
            out.push(PassageMatch {
                slug: slug.to_string(),
                heading_path: passage.heading_path.clone(),
                line: passage.lines.start + 1,
                line_count: passage.lines.len(),
                text: passage.text.clone(),
                score,
            });
        }
        Ok(out)
    }

    async fn embed_query(&self, query: &str) -> Result<Vec<f32>, VectorIndexError> {
        self.embed_batch(vec![query.to_string()])
            .await?
            .into_iter()
            .next()
            .ok_or(VectorIndexError::NoVector)
    }

    /// How many notes and passages the index holds.
    #[cfg(test)]
    async fn counts(&self) -> (usize, usize) {
        let entries = self.inner.entries.read().await;
        let passages = entries.values().map(|note| note.passages.len()).sum();
        (entries.len(), passages)
    }

    /// The slugs of the notes the index holds, sorted.
    #[cfg(test)]
    pub(crate) async fn slugs(&self) -> Vec<String> {
        let entries = self.inner.entries.read().await;
        let mut slugs: Vec<String> = entries.keys().cloned().collect();
        slugs.sort();
        slugs
    }

    /// The texts of the passages the index holds for `slug`.
    #[cfg(test)]
    pub(crate) async fn passage_texts(&self, slug: &str) -> Vec<String> {
        let entries = self.inner.entries.read().await;
        entries.get(slug).map_or_else(Vec::new, |note| {
            note.passages
                .iter()
                .map(|indexed| indexed.passage.text.clone())
                .collect()
        })
    }

    async fn save_cache(&self) {
        // Backstop for ops that started before this index was superseded
        // (e.g. an update_note mid-embed): a cancelled index must never
        // overwrite the cache file the successor now owns.
        if self.is_cancelled() {
            debug!("skipping embedding cache save: index superseded");
            return;
        }
        let cache = {
            let entries = self.inner.entries.read().await;
            cache_of(&self.inner.model_name, &entries)
        };

        let count = cache.notes.len();
        let path = self.inner.cache_path.clone();
        let result = tokio::task::spawn_blocking({
            let path = path.clone();
            move || {
                let bytes = encode_cache(&cache)?;
                crate::cave::write_atomic(&path, &bytes)?;
                Ok::<usize, VectorIndexError>(bytes.len())
            }
        })
        .await;

        let error = match result {
            Ok(Ok(bytes_len)) => {
                debug!("saved embeddings of {count} notes ({bytes_len} bytes) to cache");
                return;
            }
            Ok(Err(e)) => e,
            Err(e) => VectorIndexError::from(e),
        };
        warn!("failed to save embedding cache {}: {error}", path.display());
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Load the default quantized model from bundled resource files on disk.
fn load_bundled_model(dir: &Path) -> Result<fastembed::TextEmbedding, VectorIndexError> {
    let read = |file: &'static str| -> Result<Vec<u8>, VectorIndexError> {
        std::fs::read(dir.join(file))
            .map_err(|source| VectorIndexError::BundledModel { file, source })
    };

    let user_model = fastembed::UserDefinedEmbeddingModel::new(
        read("model.onnx")?,
        fastembed::TokenizerFiles {
            tokenizer_file: read("tokenizer.json")?,
            config_file: read("config.json")?,
            special_tokens_map_file: read("special_tokens_map.json")?,
            tokenizer_config_file: read("tokenizer_config.json")?,
        },
    )
    .with_pooling(fastembed::Pooling::Mean)
    .with_quantization(fastembed::QuantizationMode::Dynamic);

    Ok(fastembed::TextEmbedding::try_new_from_user_defined(
        user_model,
        Default::default(),
    )?)
}

/// Download a model from HuggingFace Hub and initialise it.
fn load_model_hf(
    name: &str,
    models_dir: &Path,
) -> Result<fastembed::TextEmbedding, VectorIndexError> {
    let model_enum = parse_model_name(name)?;
    let init_options = fastembed::TextInitOptions::new(model_enum)
        .with_cache_dir(models_dir.to_path_buf())
        .with_show_download_progress(false);
    Ok(fastembed::TextEmbedding::try_new(init_options)?)
}

/// Parse a model name string into a fastembed `EmbeddingModel` enum variant.
fn parse_model_name(name: &str) -> Result<fastembed::EmbeddingModel, VectorIndexError> {
    match name {
        "AllMiniLML6V2" => Ok(fastembed::EmbeddingModel::AllMiniLML6V2),
        "AllMiniLML6V2Q" => Ok(fastembed::EmbeddingModel::AllMiniLML6V2Q),
        "BGESmallENV15" => Ok(fastembed::EmbeddingModel::BGESmallENV15),
        "BGESmallENV15Q" => Ok(fastembed::EmbeddingModel::BGESmallENV15Q),
        "BGEBaseENV15" => Ok(fastembed::EmbeddingModel::BGEBaseENV15),
        "BGEBaseENV15Q" => Ok(fastembed::EmbeddingModel::BGEBaseENV15Q),
        "BGESmallZHV15" => Ok(fastembed::EmbeddingModel::BGESmallZHV15),
        "NomicEmbedTextV15" => Ok(fastembed::EmbeddingModel::NomicEmbedTextV15),
        "NomicEmbedTextV15Q" => Ok(fastembed::EmbeddingModel::NomicEmbedTextV15Q),
        "NomicEmbedTextV1" => Ok(fastembed::EmbeddingModel::NomicEmbedTextV1),
        "MultilingualE5Small" => Ok(fastembed::EmbeddingModel::MultilingualE5Small),
        "MultilingualE5Large" => Ok(fastembed::EmbeddingModel::MultilingualE5Large),
        _ => Err(VectorIndexError::UnknownModel(name.to_string())),
    }
}

const DEFAULT_EMBEDDING_MODEL: &str = "AllMiniLML6V2Q";

/// Number of passages embedded per blocking batch; a rebuild can be
/// cancelled between batches.
const EMBED_CHUNK_SIZE: usize = 32;

/// What the model reads for a passage: the note's title and the heading
/// path (`Volvo > Service > Brakes`) on the first line, so a passage keeps
/// its topic, then the passage.
fn embedding_text(title: &str, passage: &Passage) -> String {
    let mut head = title.to_string();
    for heading in &passage.heading_path {
        head.push_str(" > ");
        head.push_str(heading);
    }
    format!("{head}\n\n{}", passage.text)
}

/// The cache of `entries`, as written to disk.
fn cache_of(model_name: &str, entries: &HashMap<String, NoteEntry>) -> EmbeddingCache {
    EmbeddingCache {
        model_name: model_name.to_string(),
        notes: entries
            .iter()
            .map(|(slug, note)| {
                let dur = note
                    .mtime
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .unwrap_or_default();
                CachedNote {
                    slug: slug.clone(),
                    mtime_secs: dur.as_secs() as i64,
                    mtime_nanos: dur.subsec_nanos(),
                    passages: note
                        .passages
                        .iter()
                        .map(|indexed| CachedPassage {
                            heading_path: indexed.passage.heading_path.clone(),
                            first_line: indexed.passage.lines.start as u32,
                            end_line: indexed.passage.lines.end as u32,
                            text: indexed.passage.text.clone(),
                            vector: indexed.vector.clone(),
                        })
                        .collect(),
                }
            })
            .collect(),
    }
}

/// The bytes of the cache file: [`CACHE_MAGIC`], [`CACHE_VERSION`] padded to
/// [`CACHE_HEADER_LEN`], then the rkyv archive.
fn encode_cache(cache: &EmbeddingCache) -> Result<Vec<u8>, CacheError> {
    let archive = rkyv::to_bytes::<rkyv::rancor::Error>(cache).map_err(CacheError::Encode)?;
    let mut bytes = Vec::with_capacity(CACHE_HEADER_LEN + archive.len());
    bytes.extend_from_slice(CACHE_MAGIC);
    bytes.extend_from_slice(&CACHE_VERSION.to_le_bytes());
    bytes.extend_from_slice(&archive);
    Ok(bytes)
}

/// The cache in `bytes`, or why it cannot be used.
fn decode_cache(bytes: &[u8]) -> Result<EmbeddingCache, CacheError> {
    let version = bytes
        .get(..CACHE_HEADER_LEN)
        .and_then(|header| header.strip_prefix(CACHE_MAGIC.as_slice()))
        .and_then(|version| <[u8; 4]>::try_from(version).ok())
        .map(u32::from_le_bytes)
        .ok_or(CacheError::NoHeader)?;
    if version != CACHE_VERSION {
        return Err(CacheError::Version(version));
    }
    // rkyv needs the archive aligned; a slice into the read buffer may not be.
    let mut archive = rkyv::util::AlignedVec::<16>::with_capacity(bytes.len() - CACHE_HEADER_LEN);
    archive.extend_from_slice(&bytes[CACHE_HEADER_LEN..]);
    rkyv::from_bytes::<EmbeddingCache, rkyv::rancor::Error>(&archive).map_err(CacheError::Corrupt)
}

/// Load cached embeddings from disk. Returns an empty map on any failure,
/// for a cache of another format version (the one-vector-per-note cache of
/// earlier versions included) or if the model name doesn't match; the next
/// rebuild re-embeds everything and overwrites the cache.
fn load_cache(path: &Path, expected_model: &str) -> HashMap<String, NoteEntry> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            debug!("no embedding cache at {}", path.display());
            return HashMap::new();
        }
        Err(e) => {
            warn!("failed to read embedding cache {}: {e}", path.display());
            return HashMap::new();
        }
    };

    let cache = match decode_cache(&bytes) {
        Ok(cache) => cache,
        Err(e) => {
            info!(
                "discarding embedding cache {} ({e}), re-embedding all notes",
                path.display()
            );
            return HashMap::new();
        }
    };

    if cache.model_name != expected_model {
        info!(
            "embedding cache model {} != configured {expected_model}, re-embedding all notes",
            cache.model_name
        );
        return HashMap::new();
    }

    cache
        .notes
        .into_iter()
        .map(|note| {
            let dur = std::time::Duration::new(note.mtime_secs as u64, note.mtime_nanos);
            let passages = note
                .passages
                .into_iter()
                .map(|cached| IndexedPassage {
                    passage: Passage {
                        heading_path: cached.heading_path,
                        lines: cached.first_line as usize..cached.end_line as usize,
                        text: cached.text,
                    },
                    vector: cached.vector,
                })
                .collect();
            (
                note.slug,
                NoteEntry {
                    mtime: SystemTime::UNIX_EPOCH + dur,
                    passages,
                },
            )
        })
        .collect()
}

/// Get the filesystem modification time for a path, falling back to UNIX_EPOCH.
fn file_mtime(path: &Path) -> SystemTime {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

/// Cosine similarity between two vectors.
fn cosine_similarity(a: &[f32], b: &[f32]) -> f64 {
    let dot: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
    let norm_a: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let norm_b: f32 = b.iter().map(|x| x * x).sum::<f32>().sqrt();

    if norm_a == 0.0 || norm_b == 0.0 {
        return 0.0;
    }

    (dot / (norm_a * norm_b)) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cosine_similarity_identical_vectors() {
        let v = vec![1.0, 2.0, 3.0];
        let score = cosine_similarity(&v, &v);
        assert!((score - 1.0).abs() < 1e-6);
    }

    #[test]
    fn cosine_similarity_orthogonal_vectors() {
        let a = vec![1.0, 0.0];
        let b = vec![0.0, 1.0];
        let score = cosine_similarity(&a, &b);
        assert!(score.abs() < 1e-6);
    }

    #[test]
    fn cosine_similarity_opposite_vectors() {
        let a = vec![1.0, 2.0, 3.0];
        let b = vec![-1.0, -2.0, -3.0];
        let score = cosine_similarity(&a, &b);
        assert!((score + 1.0).abs() < 1e-6);
    }

    #[test]
    fn cosine_similarity_zero_vector() {
        let a = vec![1.0, 2.0];
        let b = vec![0.0, 0.0];
        assert_eq!(cosine_similarity(&a, &b), 0.0);
    }

    fn sample_entries() -> HashMap<String, NoteEntry> {
        let mtime = SystemTime::UNIX_EPOCH + std::time::Duration::new(1700000000, 123456789);
        let passages = vec![
            IndexedPassage {
                passage: Passage {
                    heading_path: vec!["Volvo".into(), "Service".into()],
                    lines: 4..9,
                    text: "## Service\n\nOil.".into(),
                },
                vector: vec![0.1, 0.2, 0.3],
            },
            IndexedPassage {
                passage: Passage {
                    heading_path: Vec::new(),
                    lines: 0..1,
                    text: "Intro.".into(),
                },
                vector: vec![0.4, 0.5, 0.6],
            },
        ];
        let mut entries = HashMap::new();
        entries.insert("test-note".to_string(), NoteEntry { mtime, passages });
        entries.insert(
            "empty".to_string(),
            NoteEntry {
                mtime,
                passages: Vec::new(),
            },
        );
        entries
    }

    #[test]
    fn cache_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.bin");
        let entries = sample_entries();
        let bytes = encode_cache(&cache_of("AllMiniLML6V2", &entries)).unwrap();
        assert!(bytes.starts_with(CACHE_MAGIC));
        std::fs::write(&path, &bytes).unwrap();

        let loaded = load_cache(&path, "AllMiniLML6V2");
        assert_eq!(loaded.len(), 2);
        let note = loaded.get("test-note").unwrap();
        assert_eq!(note.mtime, entries["test-note"].mtime);
        assert_eq!(note.passages.len(), 2);
        for (got, want) in note.passages.iter().zip(&entries["test-note"].passages) {
            assert_eq!(got.passage, want.passage);
            assert_eq!(got.vector, want.vector);
        }
        assert!(
            loaded["empty"].passages.is_empty(),
            "a note without text is cached too, so it is not re-embedded"
        );
    }

    #[test]
    fn cache_model_mismatch_returns_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.bin");
        let bytes = encode_cache(&cache_of("AllMiniLML6V2", &sample_entries())).unwrap();
        std::fs::write(&path, &bytes).unwrap();

        let loaded = load_cache(&path, "BGESmallENV15");
        assert!(loaded.is_empty());
    }

    /// The cache as versions before the passage index wrote it.
    #[derive(rkyv::Archive, rkyv::Serialize)]
    struct OldCache {
        model_name: String,
        entries: Vec<OldEntry>,
    }

    #[derive(rkyv::Archive, rkyv::Serialize)]
    struct OldEntry {
        slug: String,
        mtime_secs: i64,
        mtime_nanos: u32,
        vector: Vec<f32>,
    }

    #[test]
    fn an_old_format_cache_is_discarded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.bin");
        let old = OldCache {
            model_name: DEFAULT_EMBEDDING_MODEL.to_string(),
            entries: vec![OldEntry {
                slug: "note".to_string(),
                mtime_secs: 1700000000,
                mtime_nanos: 0,
                vector: vec![0.5; 384],
            }],
        };
        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&old).unwrap();
        std::fs::write(&path, &bytes).unwrap();
        assert!(load_cache(&path, DEFAULT_EMBEDDING_MODEL).is_empty());

        // A cache of another format version, header and all.
        let mut bytes =
            encode_cache(&cache_of(DEFAULT_EMBEDDING_MODEL, &sample_entries())).unwrap();
        bytes[CACHE_MAGIC.len()..CACHE_HEADER_LEN].copy_from_slice(&3u32.to_le_bytes());
        std::fs::write(&path, &bytes).unwrap();
        assert!(load_cache(&path, DEFAULT_EMBEDDING_MODEL).is_empty());
    }

    #[test]
    fn the_embedded_text_carries_the_title_and_heading_path() {
        let passage = Passage {
            heading_path: vec!["Service".into(), "Brakes".into()],
            lines: 3..5,
            text: "Pads every 30 000 km.".into(),
        };
        assert_eq!(
            embedding_text("Volvo", &passage),
            "Volvo > Service > Brakes\n\nPads every 30 000 km."
        );
    }

    #[test]
    fn cache_missing_file_returns_empty() {
        let loaded = load_cache(Path::new("/nonexistent/path.bin"), "AllMiniLML6V2");
        assert!(loaded.is_empty());
    }

    #[test]
    fn cache_corrupt_file_returns_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.bin");
        std::fs::write(&path, b"not an rkyv archive").unwrap();
        assert!(load_cache(&path, "AllMiniLML6V2").is_empty());

        let mut bytes = encode_cache(&cache_of("AllMiniLML6V2", &sample_entries())).unwrap();
        bytes.truncate(bytes.len() - 10);
        std::fs::write(&path, &bytes).unwrap();
        assert!(load_cache(&path, "AllMiniLML6V2").is_empty());
    }

    // ── With the bundled model ──────────────────────────────────────────

    /// The default model as the app ships it.
    fn bundled_model_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../granit-app/resources/models/all-MiniLM-L6-v2-onnx")
    }

    fn open_index(cave_dir: &Path) -> CaveVectorIndex {
        std::fs::create_dir_all(cave_dir.join(".granit")).unwrap();
        index_of(crate::cave::Cave::open(cave_dir.to_path_buf()).unwrap())
    }

    fn index_of(cave: crate::cave::Cave) -> CaveVectorIndex {
        let shared: SharedCave = Arc::new(Mutex::new(Some(cave)));
        let models = tempfile::tempdir().unwrap();
        CaveVectorIndex::new(shared, None, models.path(), Some(&bundled_model_dir())).unwrap()
    }

    const GARDEN: [&str; 8] = [
        "The tomatoes in the greenhouse need water every morning before the sun gets high.",
        "I planted three rows of carrots and two rows of beetroot along the south fence.",
        "Compost from the kitchen goes on the raised beds in autumn, covered with leaves.",
        "Slugs ate most of the lettuce again, so next year I will try copper tape around the beds.",
        "The apple tree was pruned in February, cutting out the crossing branches.",
        "Basil and parsley grow well on the windowsill but the coriander bolted quickly.",
        "Seed potatoes are chitting in egg boxes on the shelf in the cool shed.",
        "The strawberry runners were potted up and will be planted out in spring.",
    ];

    /// A long garden journal whose last section, far past what the model
    /// reads of a whole note, is about the car's brakes.
    fn garden_journal() -> (String, String) {
        let mut head = String::from("# Garden journal\n\n");
        for week in 0..12 {
            head.push_str(&format!("## Week {}\n\n", week + 1));
            for line in 0..4 {
                head.push_str(GARDEN[(week + line) % GARDEN.len()]);
                head.push(' ');
            }
            head.push_str("\n\n");
        }
        let full = format!(
            "{head}## Car\n\nThe brake pads and discs on the Volvo were replaced at the garage, \
             because the brakes squealed when stopping.\n"
        );
        (head, full)
    }

    fn write_fixture(dir: &Path) {
        let (_, journal) = garden_journal();
        std::fs::write(dir.join("garden-journal.md"), journal).unwrap();
        std::fs::write(
            dir.join("pasta.md"),
            "# Pasta\n\nBoil the spaghetti for nine minutes, then toss it with garlic, olive oil \
             and grated parmesan.\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("road-trip.md"),
            "# Road trip\n\nWe drove along the coast to Gothenburg, stopping for coffee and a \
             swim on the way. The rented car was small but comfortable.\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("meeting.md"),
            "# Team meeting\n\nWe agreed to move the release to next Thursday and to review the \
             backlog on Monday.\n",
        )
        .unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_passage_deep_in_a_long_note_is_found() {
        let dir = tempfile::tempdir().unwrap();
        write_fixture(dir.path());
        let index = open_index(dir.path());
        index.rebuild().await.unwrap();
        let query = "when were the brake pads on the car replaced";

        let found = index.search_passages(query, 5, 2, None).await.unwrap();
        let top = &found[0];
        assert_eq!(top.slug, "garden-journal");
        assert_eq!(top.heading_path, vec!["Garden journal", "Car"]);
        assert!(top.text.contains("brake pads"));
        let (head, full) = garden_journal();
        assert_eq!(top.line, head.lines().count() + 1, "1-based first line");
        assert_eq!(full.lines().nth(top.line - 1), Some("## Car"));
        assert!(found.iter().filter(|m| m.slug == "garden-journal").count() <= 2);

        // The whole-note embedding the index used to make never reads the
        // brakes: it is the same as the embedding of the note without them.
        let whole = index
            .embed_batch(vec![head.clone(), full.clone()])
            .await
            .unwrap();
        assert!(cosine_similarity(&whole[0], &whole[1]) > 0.999);
        let query_vec = index.embed_query(query).await.unwrap();
        let whole_score = cosine_similarity(&query_vec, &whole[1]);
        assert!(
            top.score > whole_score + 0.2,
            "passage {} vs whole note {whole_score}",
            top.score
        );

        // One passage per note: notes rank by their best passage.
        let notes = index.search_passages(query, 2, 1, None).await.unwrap();
        assert_eq!(notes[0].slug, "garden-journal");
        assert_eq!(notes.len(), 2);
        assert_ne!(notes[1].slug, "garden-journal");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn updates_replace_a_notes_passages_and_the_cache_reloads() {
        let dir = tempfile::tempdir().unwrap();
        write_fixture(dir.path());
        let index = open_index(dir.path());
        index.rebuild().await.unwrap();
        let (notes, passages) = index.counts().await;
        assert_eq!(notes, 4);
        assert!(passages > 4, "the journal is several passages");

        // A shorter journal: all its old passages go.
        std::fs::write(
            dir.path().join("garden-journal.md"),
            "# Garden journal\n\nOnly tomatoes this year.\n",
        )
        .unwrap();
        index.update_note("garden-journal").await;
        assert_eq!(index.counts().await, (4, 4));

        index.remove_note("pasta").await;
        assert_eq!(index.counts().await, (3, 3));

        // A new index of the same cave starts from the cache.
        index.cancel();
        let reopened = open_index(dir.path());
        assert_eq!(reopened.counts().await, (3, 3));

        // A superseded index never writes the cache.
        index.update_note("pasta").await;
        let cache = std::fs::read(dir.path().join(".granit/embeddings.bin")).unwrap();
        assert_eq!(decode_cache(&cache).unwrap().notes.len(), 3);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_rebuild_of_an_unscanned_cave_indexes_its_notes_and_keeps_the_cache() {
        let dir = tempfile::tempdir().unwrap();
        write_fixture(dir.path());
        let first = open_index(dir.path());
        first.rebuild().await.unwrap();
        first.cancel();

        // Mark pasta's cached passage, so a note dropped or re-embedded shows.
        let cache_path = dir.path().join(".granit/embeddings.bin");
        let mut cache = decode_cache(&std::fs::read(&cache_path).unwrap()).unwrap();
        let pasta = cache.notes.iter_mut().find(|n| n.slug == "pasta").unwrap();
        for passage in &mut pasta.passages {
            passage.text = "from the cache".into();
        }
        std::fs::write(&cache_path, encode_cache(&cache).unwrap()).unwrap();

        // A cave opened but not scanned yet.
        let index = index_of(crate::cave::Cave::new(dir.path().to_path_buf()));
        index.rebuild().await.unwrap();

        assert_eq!(
            index.slugs().await,
            ["garden-journal", "meeting", "pasta", "road-trip"]
        );
        let pasta = index.passage_texts("pasta").await;
        assert!(!pasta.is_empty());
        assert!(pasta.iter().all(|text| text == "from the cache"));
        let saved = decode_cache(&std::fs::read(&cache_path).unwrap()).unwrap();
        assert_eq!(saved.notes.len(), 4);
    }

    #[test]
    fn parse_model_name_valid() {
        assert!(parse_model_name("AllMiniLML6V2").is_ok());
        assert!(parse_model_name("BGESmallENV15").is_ok());
    }

    #[test]
    fn parse_model_name_invalid() {
        assert!(matches!(
            parse_model_name("NoSuchModel"),
            Err(VectorIndexError::UnknownModel(name)) if name == "NoSuchModel"
        ));
    }

    #[test]
    fn a_cache_that_cannot_be_used_says_why() {
        assert!(matches!(
            decode_cache(b"not an rkyv archive"),
            Err(CacheError::NoHeader)
        ));
        let mut bytes =
            encode_cache(&cache_of(DEFAULT_EMBEDDING_MODEL, &sample_entries())).unwrap();
        bytes[CACHE_MAGIC.len()..CACHE_HEADER_LEN].copy_from_slice(&3u32.to_le_bytes());
        let Err(error) = decode_cache(&bytes) else {
            panic!("a version 3 cache must not decode");
        };
        assert_eq!(error.to_string(), "its format version is 3, not 2");
    }

    #[test]
    fn a_missing_bundled_model_file_is_named() {
        let dir = tempfile::tempdir().unwrap();
        let Err(error) = load_bundled_model(dir.path()) else {
            panic!("an empty directory holds no model");
        };
        assert!(
            matches!(
                error,
                VectorIndexError::BundledModel {
                    file: "model.onnx",
                    ..
                }
            ),
            "{error}"
        );
    }

    #[test]
    fn an_index_needs_an_open_cave() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let _guard = runtime.enter();
        let models = tempfile::tempdir().unwrap();
        let result = CaveVectorIndex::new(
            Arc::new(Mutex::new(None)),
            None,
            models.path(),
            Some(&bundled_model_dir()),
        );
        assert!(matches!(result, Err(VectorIndexError::NoCaveOpen)));
    }
}
