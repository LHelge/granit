//! Images in notes: `![alt](src)` sources resolved against the note's
//! directory, decoded off the UI thread and cached for the editor.
//!
//! Which images a note has comes from the core's parse
//! ([`granit_core::markdown::LinkSpans::images`], the spans the note view
//! already keeps for links), so an image written in code is not loaded; a
//! source resolves through [`cave_image_path`], which reads it as written
//! (angle brackets, a title).
//!
//! The editor asks its image provider for a decoded image while it lays
//! out, so the provider only reads the cache; [`ImageCache::request`]
//! marks the files it has not seen as loading and returns an
//! [`ImageTicket`] for each, which the note view decodes on the background
//! executor and hands back to [`ImageCache::finish`] with the result, then
//! repaints the editor.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gpui::{Image, ImageFormat, RenderImage, SvgRenderer};
use granit_core::markdown::cave_image_path;

/// Where a note's relative image sources resolve from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageBase {
    /// The cave root.
    pub cave: PathBuf,
    /// The note's directory, cave-relative with forward slashes (`""`: the
    /// root).
    pub note_dir: String,
}

impl ImageBase {
    /// The file `src` (as written between the parentheses of `![alt](src)`)
    /// points at, or `None` for a remote or out-of-cave source.
    pub fn resolve(&self, src: &str) -> Option<PathBuf> {
        let relative = cave_image_path(&self.note_dir, src)?;
        Some(self.cave.join(relative))
    }
}

/// The format of an image file, from its extension.
fn image_format(path: &Path) -> Option<ImageFormat> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" => ImageFormat::Png,
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "gif" => ImageFormat::Gif,
        "webp" => ImageFormat::Webp,
        "svg" => ImageFormat::Svg,
        "bmp" => ImageFormat::Bmp,
        "tif" | "tiff" => ImageFormat::Tiff,
        "ico" => ImageFormat::Ico,
        _ => return None,
    })
}

/// Whether `path` names an image file the editor can show, by its extension
/// (a pasted or dropped file is added only then).
pub fn is_image_file(path: &Path) -> bool {
    image_format(path).is_some()
}

/// Why an image of a note could not be shown. Only logged: the editor draws
/// the image's source instead.
#[derive(Debug, thiserror::Error)]
pub enum ImageError {
    #[error("not an image file")]
    NotAnImage,

    /// The file resolves outside the cave (a symlink pointing out of it).
    #[error("outside the cave")]
    OutsideCave,

    #[error(transparent)]
    Io(#[from] std::io::Error),

    /// GPUI could not decode the file's bytes.
    #[error(transparent)]
    Decode(Box<dyn std::error::Error + Send + Sync>),
}

/// Read and decode the image at `path`, refusing files outside `cave` (a
/// symlink pointing out of it). Blocking; runs on the background executor.
pub fn load_image(
    cave: &Path,
    path: &Path,
    svg: SvgRenderer,
) -> Result<Arc<RenderImage>, ImageError> {
    let format = image_format(path).ok_or(ImageError::NotAnImage)?;
    let real = path.canonicalize()?;
    let root = cave.canonicalize()?;
    if !real.starts_with(&root) {
        return Err(ImageError::OutsideCave);
    }
    let bytes = std::fs::read(&real)?;
    Image::from_bytes(format, bytes)
        .to_image_data(svg)
        .map_err(|err| ImageError::Decode(err.into()))
}

enum Entry {
    Loading,
    Ready(Arc<RenderImage>),
    Failed,
}

/// An image file [`ImageCache::request`] marked as loading. Only `request`
/// issues one, and only a ticket files a result with
/// [`ImageCache::finish`], so no result can be filed for a file that was
/// never requested.
pub struct ImageTicket {
    /// The cave root, which the file must not leave.
    cave: PathBuf,
    path: PathBuf,
}

impl ImageTicket {
    /// Read and decode the ticket's file ([`load_image`]). Blocking; runs on
    /// the background executor.
    pub fn load(&self, svg: SvgRenderer) -> Result<Arc<RenderImage>, ImageError> {
        load_image(&self.cave, &self.path, svg)
    }
}

/// Decoded images by file, shared by every editor of the note view.
#[derive(Default)]
pub struct ImageCache {
    entries: RefCell<HashMap<PathBuf, Entry>>,
}

impl ImageCache {
    pub fn new() -> Rc<Self> {
        Rc::new(Self::default())
    }

    /// The decoded image at `path`, once it has loaded.
    pub fn get(&self, path: &Path) -> Option<Arc<RenderImage>> {
        match self.entries.borrow().get(path) {
            Some(Entry::Ready(image)) => Some(image.clone()),
            _ => None,
        }
    }

    /// One ticket for each file of `sources` that has not been requested
    /// yet, now marked as loading. The caller decodes it
    /// ([`ImageTicket::load`]) and hands the ticket back with the result to
    /// [`Self::finish`].
    pub fn request(&self, base: &ImageBase, sources: &[&str]) -> Vec<ImageTicket> {
        let mut entries = self.entries.borrow_mut();
        let mut out = Vec::new();
        for path in sources.iter().filter_map(|src| base.resolve(src)) {
            if !entries.contains_key(&path) {
                entries.insert(path.clone(), Entry::Loading);
                out.push(ImageTicket {
                    cave: base.cave.clone(),
                    path,
                });
            }
        }
        out
    }

    /// Record the result of decoding the file `ticket` was issued for.
    pub fn finish(&self, ticket: ImageTicket, result: Result<Arc<RenderImage>, ImageError>) {
        let path = ticket.path;
        let entry = match result {
            Ok(image) => Entry::Ready(image),
            Err(err) => {
                log::debug!("Could not load the image {}: {err}", path.display());
                Entry::Failed
            }
        };
        self.entries.borrow_mut().insert(path, entry);
    }

    /// Forget the file at `path`, so the next request reads it again (a
    /// file just written, such as a pasted image).
    pub fn forget(&self, path: &Path) {
        self.entries.borrow_mut().remove(path);
    }

    /// Forget everything, so changed files are read again (on a cave
    /// change).
    pub fn clear(&self) {
        self.entries.borrow_mut().clear();
    }

    /// The editor's image provider for a note at `base`.
    pub fn provider(
        self: &Rc<Self>,
        base: ImageBase,
    ) -> impl Fn(&str) -> Option<Arc<RenderImage>> + 'static {
        let cache = self.clone();
        move |src| cache.get(&base.resolve(src)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base(note_dir: &str) -> ImageBase {
        ImageBase {
            cave: PathBuf::from("/cave"),
            note_dir: note_dir.into(),
        }
    }

    #[test]
    fn sources_resolve_against_the_note_directory() {
        let sub = base("projects/alpha");
        assert_eq!(
            sub.resolve("img/a.png"),
            Some(PathBuf::from("/cave/projects/alpha/img/a.png"))
        );
        assert_eq!(
            sub.resolve("../b.png"),
            Some(PathBuf::from("/cave/projects/b.png"))
        );
        assert_eq!(
            sub.resolve("/top.png"),
            Some(PathBuf::from("/cave/top.png"))
        );
        assert_eq!(
            sub.resolve("<my image.png>"),
            Some(PathBuf::from("/cave/projects/alpha/my image.png"))
        );
        assert_eq!(
            sub.resolve("my%20image.png \"Title\""),
            Some(PathBuf::from("/cave/projects/alpha/my image.png"))
        );
        assert_eq!(base("").resolve("../escape.png"), None);
        assert_eq!(sub.resolve("https://example.com/a.png"), None);
        assert_eq!(sub.resolve("data:image/png;base64,AA"), None);
    }

    #[test]
    fn formats_come_from_the_extension() {
        assert_eq!(image_format(Path::new("a.PNG")), Some(ImageFormat::Png));
        assert_eq!(image_format(Path::new("a.jpeg")), Some(ImageFormat::Jpeg));
        assert_eq!(image_format(Path::new("a.svg")), Some(ImageFormat::Svg));
        assert_eq!(image_format(Path::new("a.pdf")), None);
        assert_eq!(image_format(Path::new("a")), None);
    }

    #[test]
    fn requests_are_made_once_per_file() {
        let cache = ImageCache::new();
        let note = base("sub");
        let mut tickets = cache.request(&note, &["a.png", "./a.png", "b.png"]);
        let paths: Vec<&Path> = tickets.iter().map(|ticket| ticket.path.as_path()).collect();
        assert_eq!(
            paths,
            [Path::new("/cave/sub/a.png"), Path::new("/cave/sub/b.png")]
        );
        assert!(tickets.iter().all(|ticket| ticket.cave == note.cave));
        assert!(cache.request(&note, &["a.png"]).is_empty());
        cache.finish(tickets.remove(0), Err(ImageError::NotAnImage));
        assert!(cache.get(Path::new("/cave/sub/a.png")).is_none());
        cache.forget(Path::new("/cave/sub/a.png"));
        assert_eq!(cache.request(&note, &["a.png", "b.png"]).len(), 1);
        cache.clear();
        assert_eq!(cache.request(&note, &["a.png"]).len(), 1);
    }
}
