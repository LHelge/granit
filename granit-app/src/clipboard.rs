//! The system clipboard beyond GPUI's. GPUI's clipboard holds strings,
//! images and paths only, with no HTML flavour, so [`write_html`] goes
//! through `arboard` (the crate behind the Tauri app's clipboard plugin),
//! which puts the HTML beside a plain-text alternative. Pasting an image
//! ([`image_source`]) takes GPUI's clipboard image first and asks `arboard`
//! only when GPUI found nothing there.
//!
//! The system clipboard is the [`RichClipboard`] global installed by
//! [`init`]; on Linux the app hosts what it copied, so one `arboard`
//! handle is kept for the app's lifetime for writing. Without the global
//! (tests that install none) or when the system clipboard refuses the
//! write, the plain text goes on GPUI's clipboard instead, and an image is
//! read from GPUI's clipboard alone.
//!
//! The `arboard` image read ([`ImageSource::read`]) is blocking (a round
//! trip to the clipboard's owner and a decode into pixels), so it runs off
//! the UI thread, on a `Clipboard` of its own opened for the read: arboard's
//! `Clipboard` is `Send` on every platform and may live on any thread (its
//! docs; on Windows it opens the system clipboard only for the operation,
//! on macOS it is the shared `NSPasteboard`, on Linux a handle to the
//! process's one X11 or Wayland connection), and a handle dropped after a
//! read leaves the writer's hosting alone.
//!
//! Where a pasted image comes from, per platform (GPUI 0.3.12 and arboard
//! 3.6): on macOS GPUI reads the pasteboard's PNG, JPEG, WebP, GIF, SVG,
//! BMP, TIFF, ICO or PNM data (a screenshot is PNG); on Windows it reads
//! the registered PNG, GIF, JPEG and SVG formats and `CF_DIB` (as BMP); on
//! Linux both its X11 and its Wayland clipboard read the `image/*` MIME
//! types of those formats. `arboard`'s `get_image` (RGBA pixels: an
//! `NSImage` on macOS, `CF_DIBV5`/PNG on Windows, `image/png` over X11 or
//! the Wayland data-control protocol on Linux) is the fallback for an image
//! GPUI did not read.

use std::cell::RefCell;
use std::io::Cursor;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{App, ClipboardEntry, ClipboardItem, Global, ImageFormat};
use log::{debug, warn};

/// Why the clipboard could not be written or read, or its image not saved.
#[derive(Debug, thiserror::Error)]
pub enum ClipboardError {
    /// The system clipboard (`arboard`) refused.
    #[error("the system clipboard failed: {0}")]
    System(#[from] arboard::Error),

    #[error("the image is too wide")]
    TooWide,

    #[error("the image is too tall")]
    TooTall,

    #[error("the clipboard's pixels do not fill the image")]
    PixelsMissing,

    /// The image could not be decoded (BMP, TIFF, ICO, PNM) or encoded as
    /// PNG; the source says which.
    #[error("could not convert the clipboard's image: {0}")]
    Image(#[from] image::ImageError),
}

/// Puts `html` with its plain-text alternative on a clipboard.
type HtmlWriter = Rc<dyn Fn(&str, &str) -> Result<(), ClipboardError>>;

/// Reads an image off a clipboard: `Ok(None)` when it holds none. Blocking,
/// and callable from any thread.
pub type ImageReader =
    Arc<dyn Fn() -> Result<Option<ClipboardImage>, ClipboardError> + Send + Sync>;

/// The clipboard [`write_html`] writes to and [`image_source`] falls back
/// to.
pub struct RichClipboard {
    writer: Option<HtmlWriter>,
    image_reader: Option<ImageReader>,
}

impl Global for RichClipboard {}

/// An image read from the clipboard, before it is saved
/// ([`ClipboardImage::encode_for_saving`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipboardImage {
    /// An image file's bytes, in `format` (GPUI's clipboard).
    Encoded { format: ImageFormat, bytes: Vec<u8> },
    /// Pixels, RGBA with 8 bits a channel, row by row (`arboard`).
    Rgba {
        width: usize,
        height: usize,
        bytes: Vec<u8>,
    },
}

/// Install the system clipboard. Call once at startup.
pub fn init(cx: &mut App) {
    let handle: RefCell<Option<arboard::Clipboard>> = RefCell::new(None);
    let writer: HtmlWriter = Rc::new(move |html, plain| {
        let mut handle = handle.borrow_mut();
        let opened = match handle.take() {
            Some(clipboard) => clipboard,
            None => arboard::Clipboard::new()?,
        };
        Ok(handle.insert(opened).set_html(html, Some(plain))?)
    });
    // Its own handle per read, on whichever thread reads (see the module
    // docs).
    let image_reader: ImageReader = Arc::new(|| {
        let mut clipboard = arboard::Clipboard::new()?;
        match clipboard.get_image() {
            Ok(data) => Ok(Some(ClipboardImage::Rgba {
                width: data.width,
                height: data.height,
                bytes: data.bytes.into_owned(),
            })),
            Err(arboard::Error::ContentNotAvailable) => Ok(None),
            Err(err) => Err(err.into()),
        }
    });
    cx.set_global(RichClipboard {
        writer: Some(writer),
        image_reader: Some(image_reader),
    });
}

/// The installed clipboard, installing one that does nothing (for tests
/// that set only one half).
#[cfg(test)]
fn test_clipboard(cx: &mut App) -> &mut RichClipboard {
    if cx.try_global::<RichClipboard>().is_none() {
        cx.set_global(RichClipboard {
            writer: None,
            image_reader: None,
        });
    }
    cx.global_mut::<RichClipboard>()
}

/// Replace the clipboard [`write_html`] writes to, for tests.
#[cfg(test)]
pub fn set_writer(
    writer: impl Fn(&str, &str) -> Result<(), ClipboardError> + 'static,
    cx: &mut App,
) {
    test_clipboard(cx).writer = Some(Rc::new(writer));
}

/// Replace the clipboard [`image_source`] falls back to, for tests.
#[cfg(test)]
pub fn set_image_reader(
    reader: impl Fn() -> Result<Option<ClipboardImage>, ClipboardError> + Send + Sync + 'static,
    cx: &mut App,
) {
    test_clipboard(cx).image_reader = Some(Arc::new(reader));
}

/// Put `html` on the clipboard as rich text, with `plain` for targets that
/// take plain text only. Falls back to `plain` alone on GPUI's clipboard
/// when the system clipboard cannot take HTML.
pub fn write_html(html: &str, plain: &str, cx: &mut App) {
    let writer = cx
        .try_global::<RichClipboard>()
        .and_then(|clipboard| clipboard.writer.clone());
    if let Some(writer) = writer {
        match writer(html, plain) {
            Ok(()) => return,
            Err(err) => warn!("Could not copy as rich text, copying plain text: {err}"),
        }
    }
    cx.write_to_clipboard(ClipboardItem::new_string(plain.to_string()));
}

/// Where a pasted image comes from: GPUI's clipboard already held it, or
/// `arboard` is to be asked, off the UI thread ([`ImageSource::read`]).
pub enum ImageSource {
    Read(ClipboardImage),
    Fallback(ImageReader),
}

impl ImageSource {
    /// The image, `None` when the clipboard holds none. Blocking for the
    /// fallback: run it on the background executor.
    pub fn read(self) -> Option<ClipboardImage> {
        match self {
            ImageSource::Read(image) => Some(image),
            ImageSource::Fallback(reader) => match reader() {
                Ok(image) => image,
                Err(err) => {
                    debug!("No image on the clipboard: {err}");
                    None
                }
            },
        }
    }
}

/// Where the image a paste would insert comes from: GPUI's clipboard image,
/// else the `arboard` fallback. `None` when the clipboard holds text (a
/// paste inserts it) or files (copied files are not pasted as images), or
/// when GPUI's has no image and there is no fallback.
pub fn image_source(cx: &App) -> Option<ImageSource> {
    let item = cx.read_from_clipboard();
    if let Some(item) = &item {
        let entries = item.entries();
        let text_or_files = entries.iter().any(|entry| match entry {
            ClipboardEntry::String(string) => !string.text().is_empty(),
            ClipboardEntry::ExternalPaths(_) => true,
            ClipboardEntry::Image(_) => false,
        });
        if text_or_files {
            return None;
        }
        let image = entries.iter().find_map(|entry| match entry {
            ClipboardEntry::Image(image) => Some(ClipboardImage::Encoded {
                format: image.format,
                bytes: image.bytes.clone(),
            }),
            _ => None,
        });
        if let Some(image) = image {
            return Some(ImageSource::Read(image));
        }
    }
    cx.try_global::<RichClipboard>()
        .and_then(|clipboard| clipboard.image_reader.clone())
        .map(ImageSource::Fallback)
}

/// The files a paste would add: the paths of files copied in a file manager
/// (GPUI's `ClipboardEntry::ExternalPaths`), in the clipboard's order.
/// `None` when the clipboard holds no paths.
pub fn pasted_paths(cx: &App) -> Option<Vec<PathBuf>> {
    let item = cx.read_from_clipboard()?;
    let paths: Vec<PathBuf> = item
        .entries()
        .iter()
        .filter_map(|entry| match entry {
            ClipboardEntry::ExternalPaths(paths) => Some(paths.paths()),
            _ => None,
        })
        .flatten()
        .cloned()
        .collect();
    (!paths.is_empty()).then_some(paths)
}

impl ClipboardImage {
    /// The bytes to save for the pasted image and their file extension.
    /// Formats a browser and the editor show (PNG, JPEG, GIF, WebP, SVG)
    /// are kept as they are; the others (BMP, TIFF, ICO, PNM, and raw
    /// pixels) are encoded as PNG. Blocking: run it off the UI thread.
    pub fn encode_for_saving(self) -> Result<(Vec<u8>, &'static str), ClipboardError> {
        let (format, bytes) = match self {
            ClipboardImage::Encoded { format, bytes } => (format, bytes),
            ClipboardImage::Rgba {
                width,
                height,
                bytes,
            } => {
                let (width, height) = (
                    u32::try_from(width).map_err(|_| ClipboardError::TooWide)?,
                    u32::try_from(height).map_err(|_| ClipboardError::TooTall)?,
                );
                let pixels = image::RgbaImage::from_raw(width, height, bytes)
                    .ok_or(ClipboardError::PixelsMissing)?;
                return Ok((encode_png(&pixels.into())?, "png"));
            }
        };
        let keep = match format {
            ImageFormat::Png => Some("png"),
            ImageFormat::Jpeg => Some("jpg"),
            ImageFormat::Gif => Some("gif"),
            ImageFormat::Webp => Some("webp"),
            ImageFormat::Svg => Some("svg"),
            ImageFormat::Bmp | ImageFormat::Tiff | ImageFormat::Ico | ImageFormat::Pnm => None,
        };
        if let Some(extension) = keep {
            return Ok((bytes, extension));
        }
        let decoder_format = match format {
            ImageFormat::Bmp => image::ImageFormat::Bmp,
            ImageFormat::Tiff => image::ImageFormat::Tiff,
            ImageFormat::Ico => image::ImageFormat::Ico,
            _ => image::ImageFormat::Pnm,
        };
        let decoded = image::load_from_memory_with_format(&bytes, decoder_format)?;
        Ok((encode_png(&decoded)?, "png"))
    }
}

/// `image` as a PNG file.
fn encode_png(image: &image::DynamicImage) -> Result<Vec<u8>, ClipboardError> {
    let mut out = Cursor::new(Vec::new());
    image.write_to(&mut out, image::ImageFormat::Png)?;
    Ok(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_formats_are_kept_and_others_become_png() {
        let png = ClipboardImage::Encoded {
            format: ImageFormat::Png,
            bytes: b"png bytes".to_vec(),
        };
        assert_eq!(
            png.encode_for_saving().unwrap(),
            (b"png bytes".to_vec(), "png")
        );

        let pixels = ClipboardImage::Rgba {
            width: 2,
            height: 1,
            bytes: vec![255, 0, 0, 255, 0, 0, 255, 128],
        };
        let (bytes, extension) = pixels.encode_for_saving().unwrap();
        assert_eq!(extension, "png");
        let decoded = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
            .unwrap()
            .to_rgba8();
        assert_eq!(decoded.dimensions(), (2, 1));
        assert_eq!(decoded.get_pixel(1, 0).0, [0, 0, 255, 128]);

        // A BMP (Windows' `CF_DIB`) is read and written as PNG.
        let mut bmp = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(image::RgbImage::new(3, 2))
            .write_to(&mut bmp, image::ImageFormat::Bmp)
            .unwrap();
        let (bytes, extension) = ClipboardImage::Encoded {
            format: ImageFormat::Bmp,
            bytes: bmp.into_inner(),
        }
        .encode_for_saving()
        .unwrap();
        assert_eq!(extension, "png");
        assert!(bytes.starts_with(b"\x89PNG"));

        let short = ClipboardImage::Rgba {
            width: 4,
            height: 4,
            bytes: vec![0; 4],
        };
        assert!(matches!(
            short.encode_for_saving(),
            Err(ClipboardError::PixelsMissing)
        ));

        // Bytes that are no BMP say the image could not be converted.
        let broken = ClipboardImage::Encoded {
            format: ImageFormat::Bmp,
            bytes: b"not a bmp".to_vec(),
        };
        assert!(matches!(
            broken.encode_for_saving(),
            Err(ClipboardError::Image(_))
        ));
    }
}
