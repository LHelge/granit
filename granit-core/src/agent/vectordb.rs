use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use log::{debug, info, warn};
use parking_lot::Mutex;
use tokio::sync::RwLock;

use crate::markdown::{Markdown, Passage};
use crate::state::SharedCave;

use super::AgentError;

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
}

/// Holdoff between a note mutation and the embedding update. Saves arriving
/// while the flush is armed coalesce into the same pass, so continuous
/// editing (debounced autosave) costs at most one re-embed per holdoff
/// instead of one per save. A missed update (e.g. app quit before the
/// flush) is repaired by the mtime-based [`CaveVectorIndex::rebuild`] on
/// the next cave open.
const EMBED_UPDATE_HOLDOFF: Duration = Duration::from_secs(30);

impl CaveVectorIndex {
    /// Create a new vector index for the given cave.
    ///
    /// When `bundled_model_dir` is `Some` and `model_name` is the default
    /// quantized model, the ONNX + tokenizer files are loaded directly from
    /// that directory (shipped with the app). Otherwise the model is
    /// downloaded via HuggingFace Hub into `models_dir`.
    ///
    /// Loads cached embeddings from `.granit/embeddings.bin` if the file
    /// exists and the model name matches. Does **not** rebuild — call
    /// [`rebuild`] afterwards (typically on a background task).
    ///
    /// Must be called from within a tokio runtime (an async task or a
    /// `spawn_blocking` closure); debounced updates are spawned on it.
    pub fn new(
        cave: SharedCave,
        model_name: &str,
        models_dir: &Path,
        bundled_model_dir: Option<&Path>,
    ) -> Result<Self, AgentError> {
        let runtime = tokio::runtime::Handle::try_current().map_err(|e| {
            AgentError::Embedding(format!("vector index needs a tokio runtime: {e}"))
        })?;
        let t0 = Instant::now();
        let model = if model_name == DEFAULT_EMBEDDING_MODEL {
            if let Some(dir) = bundled_model_dir {
                info!("loading bundled embedding model from {}", dir.display());
                load_bundled_model(dir)?
            } else {
                info!("downloading embedding model {model_name} from HuggingFace");
                load_model_hf(model_name, models_dir)?
            }
        } else {
            info!("downloading embedding model {model_name} from HuggingFace");
            load_model_hf(model_name, models_dir)?
        };
        info!("embedding model loaded in {:.1?}", t0.elapsed());

        let cache_path = {
            let guard = cave.lock();
            let cave_ref = guard.as_ref().ok_or_else(|| {
                AgentError::Embedding("cave must be open when building the vector index".into())
            })?;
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
            }),
        })
    }

    /// Queue a debounced embedding update for `slug`.
    ///
    /// The first call arms a flush task that sleeps for
    /// [`EMBED_UPDATE_HOLDOFF`], then embeds every slug queued in the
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
            tokio::time::sleep(EMBED_UPDATE_HOLDOFF).await;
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
    pub async fn rebuild(&self) -> Result<(), AgentError> {
        let rebuild_start = Instant::now();

        // Snapshot cached entry mtimes so we can compare without holding the
        // async RwLock across the sync cave mutex.
        let cached_mtimes: HashMap<String, SystemTime> = {
            let entries = self.inner.entries.read().await;
            entries.iter().map(|(k, v)| (k.clone(), v.mtime)).collect()
        };

        let (slugs_with_mtimes, notes_to_embed) = {
            // Collect slug → mtime from the cave, and identify which need (re-)embedding.
            let cave_guard = self.inner.cave.lock();
            let cave = cave_guard.as_ref().ok_or(AgentError::Embedding(
                "cave not open during rebuild".to_string(),
            ))?;

            let note_paths = cave.note_paths();

            let mut slugs_with_mtimes: Vec<(String, SystemTime)> = Vec::new();
            let mut need_embedding: Vec<(String, SystemTime)> = Vec::new();

            for (slug, abs_path) in note_paths {
                let mtime = file_mtime(abs_path);
                slugs_with_mtimes.push((slug.clone(), mtime));

                let needs_update = match cached_mtimes.get(slug.as_str()) {
                    Some(existing) => *existing != mtime,
                    None => true,
                };

                if needs_update {
                    need_embedding.push((slug.clone(), mtime));
                }
            }

            // Read the bodies of the notes that need embedding (still under
            // the cave lock); they are split after it is released.
            let bodies: Vec<(String, SystemTime, String)> = need_embedding
                .into_iter()
                .filter_map(|(slug, mtime)| {
                    let doc = cave.read_note(&slug).ok()?;
                    Some((slug, mtime, doc.content))
                })
                .collect();

            (slugs_with_mtimes, bodies)
        };

        // Split on a blocking thread, outside the cave lock: two markdown
        // passes per note add up over a whole cave. A superseded rebuild
        // stops between notes.
        let notes_to_embed = tokio::task::spawn_blocking({
            let index = self.clone();
            move || {
                let mut split = Vec::with_capacity(notes_to_embed.len());
                for (slug, mtime, body) in notes_to_embed {
                    if index.is_cancelled() {
                        return None;
                    }
                    let passages = Markdown::passages(&body);
                    split.push((slug, mtime, passages));
                }
                Some(split)
            }
        })
        .await
        .map_err(|e| AgentError::Embedding(format!("spawn_blocking panicked: {e}")))?;
        let Some(notes_to_embed): Option<Vec<(String, SystemTime, Vec<Passage>)>> = notes_to_embed
        else {
            info!("vector index rebuild cancelled (index superseded)");
            return Ok(());
        };

        let cached_count = slugs_with_mtimes.len() - notes_to_embed.len();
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
            slugs_with_mtimes.len(),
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
        let current_slugs: std::collections::HashSet<&str> =
            slugs_with_mtimes.iter().map(|(s, _)| s.as_str()).collect();

        let passage_count = {
            let mut entries = self.inner.entries.write().await;

            // Remove entries for notes that no longer exist.
            entries.retain(|slug, _| current_slugs.contains(slug.as_str()));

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
            slugs_with_mtimes.len(),
            passage_count
        );

        Ok(())
    }

    /// Embed `texts` in one blocking call (fastembed is synchronous). The
    /// texts are one batch: the default model's dynamic quantization does
    /// not allow fastembed's own batching.
    async fn embed_batch(&self, texts: Vec<String>) -> Result<Vec<Vec<f32>>, AgentError> {
        let model = Arc::clone(&self.inner.model);
        tokio::task::spawn_blocking(move || model.lock().embed(texts, None))
            .await
            .map_err(|e| AgentError::Embedding(format!("spawn_blocking panicked: {e}")))?
            .map_err(|e| AgentError::Embedding(e.to_string()))
    }

    /// Re-embed a single note after it has been saved or created.
    pub async fn update_note(&self, slug: &str) {
        if self.is_cancelled() {
            debug!("skipping embedding update for {slug}: index superseded");
            return;
        }
        let data = {
            let cave_guard = self.inner.cave.lock();
            let cave = match cave_guard.as_ref() {
                Some(c) => c,
                None => {
                    debug!("skipping embedding update for {slug}: no cave open");
                    return;
                }
            };
            let abs_path = match cave.note_paths().get(slug) {
                Some(p) => p.clone(),
                None => {
                    debug!("skipping embedding update for {slug}: not in note index");
                    return;
                }
            };
            let mtime = file_mtime(&abs_path);
            let content = match cave.read_note(slug) {
                Ok(doc) => doc.content,
                Err(e) => {
                    warn!("skipping embedding update for {slug}: failed to read note: {e}");
                    return;
                }
            };
            (mtime, content)
        };

        // The cave lock is released; split on a blocking thread (CPU work).
        let (mtime, content) = data;
        let passages = match tokio::task::spawn_blocking(move || Markdown::passages(&content)).await
        {
            Ok(passages) => passages,
            Err(e) => {
                warn!("splitting {slug} for embedding panicked: {e}");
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
    pub async fn remove_note(&self, slug: &str) {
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
    ) -> Result<Vec<PassageMatch>, AgentError> {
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

    /// Embed a query and find the top N most similar notes, each scored by
    /// its best passage, with at least `threshold` when one is given.
    pub async fn search(
        &self,
        query: &str,
        n: usize,
        threshold: Option<f64>,
    ) -> Result<Vec<(f64, String)>, AgentError> {
        Ok(self
            .search_passages(query, n, 1, threshold)
            .await?
            .into_iter()
            .map(|found| (found.score, found.slug))
            .collect())
    }

    async fn embed_query(&self, query: &str) -> Result<Vec<f32>, AgentError> {
        self.embed_batch(vec![query.to_string()])
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| AgentError::Embedding("empty embedding result".to_string()))
    }

    /// How many notes and passages the index holds.
    #[cfg(test)]
    async fn counts(&self) -> (usize, usize) {
        let entries = self.inner.entries.read().await;
        let passages = entries.values().map(|note| note.passages.len()).sum();
        (entries.len(), passages)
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
        let result = tokio::task::spawn_blocking(move || {
            let bytes = encode_cache(&cache)?;
            crate::cave::write_atomic(&path, &bytes)
                .map_err(|e| format!("writing {}: {e}", path.display()))?;
            Ok::<usize, String>(bytes.len())
        })
        .await;

        match result {
            Ok(Ok(bytes_len)) => {
                debug!("saved embeddings of {count} notes ({bytes_len} bytes) to cache")
            }
            Ok(Err(e)) => warn!("failed to save embedding cache: {e}"),
            Err(e) => warn!("save_cache task panicked: {e}"),
        }
    }
}

// ---------------------------------------------------------------------------
// VectorStoreIndex implementation
// ---------------------------------------------------------------------------

use rig_core::vector_store::request::{Filter, VectorSearchRequest};
use rig_core::vector_store::{
    VectorSearchIdResult, VectorSearchResult, VectorStoreError, VectorStoreIndex,
};

impl VectorStoreIndex for CaveVectorIndex {
    type Filter = Filter<serde_json::Value>;

    async fn top_n<T: serde::de::DeserializeOwned + Send>(
        &self,
        req: VectorSearchRequest<Self::Filter>,
    ) -> Result<Vec<VectorSearchResult<T>>, VectorStoreError> {
        let results = self
            .search(req.query(), req.samples() as usize, req.threshold())
            .await
            .map_err(|e| VectorStoreError::DatastoreError(Box::new(e)))?;

        let mut out = Vec::with_capacity(results.len());
        for (score, slug) in results {
            // Load note content from cave at query time.
            let content = {
                let cave_guard = self.inner.cave.lock();
                match cave_guard.as_ref() {
                    Some(cave) => cave.read_note(&slug).ok().map(|d| d.content),
                    None => None,
                }
            };

            let doc_value = serde_json::json!({
                "slug": slug,
                "content": content.unwrap_or_default(),
            });

            let document: T =
                serde_json::from_value(doc_value).map_err(VectorStoreError::JsonError)?;

            out.push(VectorSearchResult {
                score,
                id: slug,
                document,
            });
        }

        Ok(out)
    }

    async fn top_n_ids(
        &self,
        req: VectorSearchRequest<Self::Filter>,
    ) -> Result<Vec<VectorSearchIdResult>, VectorStoreError> {
        let results = self
            .search(req.query(), req.samples() as usize, req.threshold())
            .await
            .map_err(|e| VectorStoreError::DatastoreError(Box::new(e)))?;
        Ok(results
            .into_iter()
            .map(|(score, id)| VectorSearchIdResult { score, id })
            .collect())
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Load the default quantized model from bundled resource files on disk.
fn load_bundled_model(dir: &Path) -> Result<fastembed::TextEmbedding, AgentError> {
    let read = |name: &str| -> Result<Vec<u8>, AgentError> {
        std::fs::read(dir.join(name))
            .map_err(|e| AgentError::Embedding(format!("failed to read bundled {name}: {e}")))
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

    fastembed::TextEmbedding::try_new_from_user_defined(user_model, Default::default())
        .map_err(|e| AgentError::Embedding(e.to_string()))
}

/// Download a model from HuggingFace Hub and initialise it.
fn load_model_hf(name: &str, models_dir: &Path) -> Result<fastembed::TextEmbedding, AgentError> {
    let model_enum = parse_model_name(name)?;
    let init_options = fastembed::InitOptions::new(model_enum)
        .with_cache_dir(models_dir.to_path_buf())
        .with_show_download_progress(false);
    fastembed::TextEmbedding::try_new(init_options)
        .map_err(|e| AgentError::Embedding(e.to_string()))
}

/// Parse a model name string into a fastembed `EmbeddingModel` enum variant.
fn parse_model_name(name: &str) -> Result<fastembed::EmbeddingModel, AgentError> {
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
        _ => Err(AgentError::Embedding(format!(
            "unknown embedding model: {name}"
        ))),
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
fn encode_cache(cache: &EmbeddingCache) -> Result<Vec<u8>, String> {
    let archive = rkyv::to_bytes::<rkyv::rancor::Error>(cache)
        .map_err(|e| format!("rkyv serialization failed: {e}"))?;
    let mut bytes = Vec::with_capacity(CACHE_HEADER_LEN + archive.len());
    bytes.extend_from_slice(CACHE_MAGIC);
    bytes.extend_from_slice(&CACHE_VERSION.to_le_bytes());
    bytes.extend_from_slice(&archive);
    Ok(bytes)
}

/// The cache in `bytes`, or why it cannot be used.
fn decode_cache(bytes: &[u8]) -> Result<EmbeddingCache, String> {
    let header = bytes
        .get(..CACHE_HEADER_LEN)
        .filter(|header| header.starts_with(CACHE_MAGIC))
        .ok_or("it predates the passage index")?;
    let version = u32::from_le_bytes(
        header[CACHE_MAGIC.len()..]
            .try_into()
            .expect("the header ends with four version bytes"),
    );
    if version != CACHE_VERSION {
        return Err(format!(
            "its format version is {version}, not {CACHE_VERSION}"
        ));
    }
    // rkyv needs the archive aligned; a slice into the read buffer may not be.
    let mut archive = rkyv::util::AlignedVec::<16>::with_capacity(bytes.len() - CACHE_HEADER_LEN);
    archive.extend_from_slice(&bytes[CACHE_HEADER_LEN..]);
    rkyv::from_bytes::<EmbeddingCache, rkyv::rancor::Error>(&archive)
        .map_err(|e| format!("it is corrupt: {e}"))
}

/// Resolve the model name from config, falling back to the default.
pub fn resolve_model_name(config_model: Option<&str>) -> &str {
    config_model.unwrap_or(DEFAULT_EMBEDDING_MODEL)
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
        let cave = crate::cave::Cave::open(cave_dir.to_path_buf()).unwrap();
        let shared: SharedCave = Arc::new(Mutex::new(Some(cave)));
        let models = tempfile::tempdir().unwrap();
        CaveVectorIndex::new(
            shared,
            DEFAULT_EMBEDDING_MODEL,
            models.path(),
            Some(&bundled_model_dir()),
        )
        .unwrap()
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

        // Notes rank by their best passage.
        let notes = index.search(query, 2, None).await.unwrap();
        assert_eq!(notes[0].1, "garden-journal");
        assert_eq!(notes.len(), 2);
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

    /// Measurements for choosing sizes and thresholds, not a check: run with
    /// `cargo test -p granit-core --release measure_passage_index -- --ignored --nocapture`,
    /// and `GRANIT_MEASURE_CAVE=<a copy of a cave>` to measure that cave too
    /// (its `.granit/embeddings.bin` is rewritten).
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn measure_passage_index() {
        let fixture = tempfile::tempdir().unwrap();
        write_fixture(fixture.path());
        let index = open_index(fixture.path());

        // What the model reads: fastembed truncates at the tokenizer's limit.
        {
            let model = index.inner.model.lock();
            let long = vec!["word"; 2000].join(" ");
            let read = model.tokenizer.encode(long.as_str(), true).unwrap().len();
            println!("tokens the model reads of a long text: {read}");
            let prose = format!("Garden journal > Week 1\n\n{}", GARDEN.join(" ").repeat(2));
            let words = prose.split_whitespace().count();
            let tokens = model.tokenizer.encode(prose.as_str(), true).unwrap().len();
            println!("prose: {words} words -> {tokens} tokens");
        }

        index.rebuild().await.unwrap();
        let probes = [
            ("when were the brake pads on the car replaced", true),
            ("how do I keep slugs off the lettuce", true),
            ("cooking spaghetti with garlic", true),
            ("when is the release", true),
            ("quantum chromodynamics lattice simulation", false),
            ("tax return deadline for freelancers", false),
            ("the history of the Roman empire", false),
        ];
        for (query, related) in probes {
            let found = index.search_passages(query, 3, 2, None).await.unwrap();
            let scores: Vec<String> = found
                .iter()
                .map(|m| format!("{}:{:.3}", m.slug, m.score))
                .collect();
            println!(
                "fixture [{}] {query}: {}",
                if related { "related" } else { "unrelated" },
                scores.join(", ")
            );
        }

        let Ok(cave) = std::env::var("GRANIT_MEASURE_CAVE") else {
            return;
        };
        let cave = PathBuf::from(cave);
        let _ = std::fs::remove_file(cave.join(".granit/embeddings.bin"));
        let index = open_index(&cave);
        let started = Instant::now();
        index.rebuild().await.unwrap();
        let (notes, passages) = index.counts().await;
        let size = std::fs::metadata(cave.join(".granit/embeddings.bin"))
            .map(|m| m.len())
            .unwrap_or(0);
        println!(
            "{}: {notes} notes, {passages} passages, rebuilt in {:.1?}, cache {size} bytes",
            cave.display(),
            started.elapsed()
        );
        let started = Instant::now();
        index.rebuild().await.unwrap();
        println!("second rebuild (all cached): {:.1?}", started.elapsed());
        if let Ok(queries) = std::env::var("GRANIT_MEASURE_QUERIES") {
            for query in queries.split('|') {
                let found = index.search_passages(query, 5, 2, None).await.unwrap();
                let scores: Vec<String> = found.iter().map(|m| format!("{:.3}", m.score)).collect();
                println!("{query}: {}", scores.join(", "));
            }
        }
    }

    #[test]
    fn parse_model_name_valid() {
        assert!(parse_model_name("AllMiniLML6V2").is_ok());
        assert!(parse_model_name("BGESmallENV15").is_ok());
    }

    #[test]
    fn parse_model_name_invalid() {
        assert!(parse_model_name("NoSuchModel").is_err());
    }
}
