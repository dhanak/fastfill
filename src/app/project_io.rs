//! File dialogs and archive work run outside the application update loop.

use crate::picker::ImportedImage;
use fastfill::correction::{PageCorrection, correct_image};
use fastfill::project::{
    LoadedAsset, LoadedProject, PdfSources, Project, decode_editor_page,
    load_archive_with_images,
};
use iced::widget::image::Handle;
use std::collections::BTreeMap;
use std::io::{Cursor, Read, Seek};
use std::path::PathBuf;
use std::sync::Arc;

#[cfg(test)]
mod tests;

#[derive(Debug)]
pub(crate) struct OpenedProject {
    pub(super) project: Project,
    pub(super) images: Vec<Option<ImportedImage>>,
    pub(super) pdf_sources: PdfSources,
    pub(super) path: Option<PathBuf>,
    pub(super) name: String,
}

#[derive(Debug)]
pub(crate) struct SaveSnapshot {
    pub(super) project: Project,
    pub(super) images: Vec<Option<Handle>>,
    pub(super) pdf_sources: PdfSources,
}

#[derive(Clone, Debug)]
pub(crate) struct SaveReceipt {
    pub(super) path: Option<PathBuf>,
    pub(super) name: String,
}

pub(super) fn prepare_opened(
    loaded: LoadedProject,
    path: Option<PathBuf>,
    name: String,
) -> Result<OpenedProject, String> {
    let directory = path
        .as_ref()
        .and_then(|p| p.parent())
        .map(std::path::Path::to_path_buf);
    let images = loaded
        .assets
        .into_iter()
        .map(|(name, asset)| {
            let image = ImportedImage::from_validated(
                name.clone(),
                asset.bytes,
                asset.info,
                directory.clone(),
            );
            (name, image)
        })
        .collect::<BTreeMap<_, _>>();
    let pages = loaded
        .project
        .pages
        .iter()
        .enumerate()
        .map(|(index, page)| {
            decode_editor_page(page).map_err(|error| {
                format!("Page {} cannot be edited yet: {error}", index + 1)
            })?;
            if page.source_pdf.is_some() {
                return Ok(None);
            }
            images
                .get(&page.source_asset)
                .cloned()
                .map(Some)
                .ok_or_else(|| "Page image is missing.".into())
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(OpenedProject {
        project: loaded.project,
        images: pages,
        pdf_sources: loaded.pdf_sources,
        path,
        name,
    })
}

pub(super) async fn open_project(
    directory: Option<PathBuf>,
) -> Result<Option<Arc<OpenedProject>>, String> {
    let mut dialog = rfd::AsyncFileDialog::new()
        .set_title("Open project")
        .add_filter("FastFill project", &["docscan"]);
    if let Some(directory) = directory.filter(|p| p.is_dir()) {
        dialog = dialog.set_directory(directory);
    }
    let Some(file) = dialog.pick_file().await else {
        return Ok(None);
    };
    #[cfg(not(target_arch = "wasm32"))]
    let opened = open_project_path(file.path().to_path_buf())?;
    #[cfg(target_arch = "wasm32")]
    let opened = {
        // Check browser file size before its read allocates the whole ZIP.
        if file.inner().size() > 610.0 * 1024.0 * 1024.0 {
            return Err("Project file exceeds the browser size limit.".into());
        }
        decode_project(Cursor::new(file.read().await), None, file.file_name())?
    };
    Ok(Some(Arc::new(opened)))
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn open_project_path(
    path: PathBuf,
) -> Result<OpenedProject, String> {
    if !path
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|extension| extension.eq_ignore_ascii_case("docscan"))
    {
        return Err("FastFill can only open .docscan projects.".into());
    }
    let path = if path.is_absolute() {
        path
    } else {
        std::env::current_dir()
            .map_err(|error| format!("Could not locate project: {error}"))?
            .join(path)
    };
    let name = path
        .file_name()
        .ok_or("Project filename is missing.")?
        .to_string_lossy()
        .into_owned();
    decode_project(
        std::fs::File::open(&path)
            .map_err(|error| format!("Could not read project: {error}"))?,
        Some(path),
        name,
    )
}

pub(super) fn decode_project(
    reader: impl Read + Seek,
    path: Option<PathBuf>,
    name: String,
) -> Result<OpenedProject, String> {
    let mut pixels = BTreeMap::new();
    let mut on_image = |name: &str, image: image::DynamicImage| {
        let image = image.into_rgba8();
        pixels.insert(
            name.to_owned(),
            Handle::from_rgba(image.width(), image.height(), image.into_raw()),
        );
    };
    let loaded = load_archive_with_images(reader, &mut on_image)
        .map_err(|error| error.to_string())?;
    let mut opened = prepare_opened(loaded, path, name)?;
    // One source decode per asset, but a separate corrected display per page.
    // Stage everything privately; an error must not install a partial project.
    for (index, (page, image)) in opened
        .project
        .pages
        .iter()
        .zip(&mut opened.images)
        .enumerate()
    {
        let Some(image) = image else {
            continue;
        };
        let source = pixels
            .get(&page.source_asset)
            .ok_or("Page image pixels are missing.")?;
        image.display = Some(source.clone());
        let correction = PageCorrection::from(page);
        if correction != PageCorrection::default() {
            let Handle::Rgba {
                width,
                height,
                pixels,
                ..
            } = source
            else {
                return Err(
                    "Source pixels must be decoded before editing.".into()
                );
            };
            let source = image::RgbaImage::from_raw(
                *width,
                *height,
                pixels.as_ref().to_vec(),
            )
            .ok_or("Source pixels are invalid.")?;
            let corrected =
                correct_image(&source, correction).map_err(|error| {
                    format!("Page {} correction failed: {error}", index + 1)
                })?;
            image.set_pixels(corrected);
        }
    }
    Ok(opened)
}

pub(super) fn encode_snapshot(
    snapshot: SaveSnapshot,
) -> Result<LoadedProject, String> {
    if snapshot.images.len() != snapshot.project.pages.len() {
        return Err("Page image count does not match the document.".into());
    }
    let mut assets = BTreeMap::new();
    for (page, handle) in snapshot.project.pages.iter().zip(snapshot.images) {
        if page.source_pdf.is_some() {
            continue;
        }
        if assets.contains_key(&page.source_asset) {
            continue;
        }
        let bytes = encode_page_image(page, handle.as_ref())?;
        // The archive writer performs full validation before any file commit.
        let info = fastfill::image_input::inspect_image(&bytes)
            .map_err(|error| error.to_string())?;
        assets.insert(page.source_asset.clone(), LoadedAsset { bytes, info });
    }
    Ok(LoadedProject {
        project: snapshot.project,
        assets,
        pdf_sources: snapshot.pdf_sources,
    })
}

pub(super) fn encode_page_image(
    page: &fastfill::project::ProjectPage,
    handle: Option<&Handle>,
) -> Result<Vec<u8>, String> {
    match handle {
        Some(Handle::Bytes(_, bytes)) => Ok(bytes.as_ref().to_vec()),
        Some(Handle::Rgba {
            width,
            height,
            pixels,
            ..
        }) => {
            let image = image::RgbaImage::from_raw(
                *width,
                *height,
                pixels.as_ref().to_vec(),
            )
            .ok_or_else(|| "Page pixels are invalid.".to_string())?;
            encode_png(&image::DynamicImage::ImageRgba8(image))
        }
        Some(Handle::Path(_, _)) => {
            Err("Page image data must be loaded before saving.".into())
        }
        None => {
            let width = u32::try_from(page.source_pixel_width)
                .map_err(|error| error.to_string())?;
            let height = u32::try_from(page.source_pixel_height)
                .map_err(|error| error.to_string())?;
            encode_png(&image::DynamicImage::ImageRgb8(
                image::RgbImage::from_pixel(
                    width,
                    height,
                    image::Rgb([255, 255, 255]),
                ),
            ))
        }
    }
}

fn encode_png(image: &image::DynamicImage) -> Result<Vec<u8>, String> {
    let mut bytes = Cursor::new(Vec::new());
    image
        .write_to(&mut bytes, image::ImageFormat::Png)
        .map_err(|error| format!("Could not encode page image: {error}"))?;
    Ok(bytes.into_inner())
}

// Keep one async interface: native saving awaits the file dialog.
#[cfg_attr(target_arch = "wasm32", allow(clippy::unused_async))]
pub(super) async fn save_project(
    snapshot: SaveSnapshot,
    path: Option<PathBuf>,
    directory: Option<PathBuf>,
    name: String,
) -> Result<Option<SaveReceipt>, String> {
    // Native Save writes the existing path; Save as uses the native dialog.
    #[cfg(not(target_arch = "wasm32"))]
    {
        if let Some(path) = path {
            let archive = encode_snapshot(snapshot)?;
            fastfill::project::save_archive_file(&archive, &path)
                .map_err(|error| error.to_string())?;
            return Ok(Some(receipt(path)));
        }
        let mut dialog = rfd::AsyncFileDialog::new()
            .set_title("Save project")
            .set_file_name(&name)
            .add_filter("FastFill project", &["docscan"]);
        if let Some(directory) = directory.filter(|p| p.is_dir()) {
            dialog = dialog.set_directory(directory);
        }
        let Some(file) = dialog.save_file().await else {
            return Ok(None);
        };
        let archive = encode_snapshot(snapshot)?;
        fastfill::project::save_archive_file(&archive, file.path())
            .map_err(|error| error.to_string())?;
        Ok(Some(receipt(file.path().to_path_buf())))
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (path, directory);
        let archive = encode_snapshot(snapshot)?;
        let mut zip = Cursor::new(Vec::new());
        fastfill::project::save_archive(&archive, &mut zip)
            .map_err(|error| error.to_string())?;
        crate::browser_download::download(
            &name,
            &zip.into_inner(),
            "application/zip",
        )?;
        Ok(Some(SaveReceipt { path: None, name }))
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn receipt(path: PathBuf) -> SaveReceipt {
    SaveReceipt {
        name: path.file_name().map_or_else(
            || "Project.docscan".into(),
            |name| name.to_string_lossy().into_owned(),
        ),
        path: Some(path),
    }
}
