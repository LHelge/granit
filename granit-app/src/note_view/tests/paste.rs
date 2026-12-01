//! Pasting an image from the clipboard: saved into the images folder or
//! beside the note, linked on its own line, shown, undone in one step; a
//! failure or a template shows the header's error. The clipboard is the
//! test platform's (GPUI's path) or a fake `arboard` reader, never the real
//! one.

use std::io::Cursor;
use std::path::Path;

use gpui::{AppContext as _, ClipboardItem, Image, ImageFormat, TestAppContext};

use super::{focus_at_end, open, open_template, template_cave, text, view, App, NOTE_A_BODY};
use crate::clipboard::{self, ClipboardImage};
use crate::config_ops;
use crate::note_view::paste::NOT_A_NOTE;
use crate::tests::fixture_cave;

/// A small PNG file.
fn png() -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        8,
        6,
        image::Rgba([200, 30, 30, 255]),
    ))
    .write_to(&mut out, image::ImageFormat::Png)
    .unwrap();
    out.into_inner()
}

fn set_images_folder(folder: &str, cx: &mut TestAppContext) {
    let folder = folder.to_string();
    cx.update(|cx| config_ops::update_config(cx, |config| config.images_folder = Some(folder)))
        .unwrap();
}

/// Paste the way the key does: the editor has the focus and gets the
/// action, then passes it on when the clipboard holds no text.
fn paste(app: &App, cx: &mut TestAppContext) {
    cx.dispatch_action(app.window, zorite_editor::Paste);
    cx.run_until_parked();
    app.draw(cx);
}

/// The files in `dir`, by name.
fn files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

fn header_error(app: &App, cx: &mut TestAppContext) -> Option<String> {
    let view = view(app, cx);
    cx.read_entity(&view, |view, _| {
        view.header_error().map(|error| error.to_string())
    })
}

fn is_cached(app: &App, path: &Path, cx: &mut TestAppContext) -> bool {
    let view = view(app, cx);
    cx.read_entity(&view, |view, _| view.image_cache.get(path).is_some())
}

#[gpui::test]
fn a_pasted_image_goes_into_the_images_folder_on_its_own_line(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    set_images_folder("assets/images", cx);
    open(&app, "a", cx);
    focus_at_end(&app, cx);
    let bytes = png();
    cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(
        ImageFormat::Png,
        bytes.clone(),
    )));
    paste(&app, cx);

    let saved = files(&dir.path().join("assets/images"));
    assert_eq!(saved.len(), 1, "{saved:?}");
    let name = &saved[0];
    assert!(
        name.starts_with("a-")
            && name.ends_with(".png")
            && name.len() == "a-20261201-101010.png".len(),
        "{name}"
    );
    let file = dir.path().join("assets/images").join(name);
    assert_eq!(std::fs::read(&file).unwrap(), bytes, "saved as it was");
    // NOTE_A_BODY ends with a line break: a blank line, then the image line.
    assert_eq!(
        text(&app, cx),
        format!("{NOTE_A_BODY}\n![](/assets/images/{name})\n")
    );
    assert!(is_cached(&app, &file, cx), "the picture is shown");
    assert_eq!(header_error(&app, cx), None);

    // One undo step takes the line out again.
    cx.dispatch_action(app.window, zorite_editor::Undo);
    cx.run_until_parked();
    assert_eq!(text(&app, cx), NOTE_A_BODY);
}

#[gpui::test]
fn without_an_images_folder_the_image_goes_beside_the_note(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    // GPUI's clipboard holds nothing: the image comes from the fallback.
    cx.update(|cx| {
        clipboard::set_image_reader(
            || {
                Ok(Some(ClipboardImage::Rgba {
                    width: 2,
                    height: 2,
                    bytes: vec![90; 16],
                }))
            },
            cx,
        )
    });
    open(&app, "b", cx);
    focus_at_end(&app, cx);
    paste(&app, cx);

    let saved: Vec<String> = files(&dir.path().join("sub"))
        .into_iter()
        .filter(|name| name.ends_with(".png"))
        .collect();
    assert_eq!(saved.len(), 1, "{saved:?}");
    let name = &saved[0];
    assert!(name.starts_with("b-"), "{name}");
    let file = dir.path().join("sub").join(name);
    assert!(std::fs::read(&file).unwrap().starts_with(b"\x89PNG"));
    assert!(
        text(&app, cx).ends_with(&format!("\n\n![]({name})\n")),
        "{:?}",
        text(&app, cx)
    );
    assert!(is_cached(&app, &file, cx));
}

#[gpui::test]
fn a_failed_save_shows_in_the_header_and_inserts_nothing(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    // A file where the images folder should be.
    std::fs::write(dir.path().join("pictures"), "not a folder").unwrap();
    let app = App::with_cave(dir.path(), cx);
    set_images_folder("pictures", cx);
    open(&app, "a", cx);
    focus_at_end(&app, cx);
    cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(
        ImageFormat::Png,
        png(),
    )));
    paste(&app, cx);

    assert_eq!(text(&app, cx), NOTE_A_BODY);
    let error = header_error(&app, cx).expect("the error is shown");
    assert!(error.starts_with("Could not paste the image"), "{error}");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("pictures")).unwrap(),
        "not a folder"
    );
}

#[gpui::test]
fn a_template_refuses_a_pasted_image(cx: &mut TestAppContext) {
    let dir = template_cave();
    let app = App::with_cave(dir.path(), cx);
    open_template(&app, "day", cx);
    let before = text(&app, cx);
    focus_at_end(&app, cx);
    cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(
        ImageFormat::Png,
        png(),
    )));
    paste(&app, cx);

    assert_eq!(text(&app, cx), before);
    assert_eq!(header_error(&app, cx).as_deref(), Some(NOT_A_NOTE));
    assert_eq!(files(&dir.path().join(".granit/templates")), ["day.md"]);
}

#[gpui::test]
fn text_on_the_clipboard_is_pasted_as_text(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    // Even with an image the fallback would read.
    cx.update(|cx| {
        clipboard::set_image_reader(
            || {
                Ok(Some(ClipboardImage::Rgba {
                    width: 1,
                    height: 1,
                    bytes: vec![0; 4],
                }))
            },
            cx,
        )
    });
    open(&app, "a", cx);
    focus_at_end(&app, cx);
    cx.write_to_clipboard(ClipboardItem::new_string("pasted".into()));
    paste(&app, cx);

    assert_eq!(text(&app, cx), format!("{NOTE_A_BODY}pasted"));
    assert!(
        !files(dir.path()).iter().any(|name| name.ends_with(".png")),
        "no image was saved"
    );
}
