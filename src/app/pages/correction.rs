//! Accepted page versions share annotation history through opaque context keys.

use super::EditorPage;
use fastfill::correction::{PageCorrection, PageMapping, corrected_dimensions};
use fastfill::geometry::Size;
use fastfill::project::{
    ProjectAnnotation, ProjectPage, encode_corrected_editor_page,
};
use iced::widget::image::Handle;

#[derive(Debug)]
pub(super) struct PageVersion {
    metadata: ProjectPage,
    size: Size,
    display: Option<Handle>,
    pixels: Size,
    retained_bytes: usize,
}

impl PageVersion {
    fn new(
        metadata: ProjectPage,
        size: Size,
        display: Option<Handle>,
        pixels: Size,
    ) -> Self {
        let annotation_bytes = metadata.annotations.iter().map(|item| {
            std::mem::size_of::<ProjectAnnotation>()
                + match item {
                    ProjectAnnotation::Freehand { points, .. } => {
                        points.len()
                            * std::mem::size_of::<
                                fastfill::project::NormalizedPoint,
                            >()
                    }
                    ProjectAnnotation::Text {
                        text, font_family, ..
                    } => text.len() + font_family.len(),
                    ProjectAnnotation::Shape { .. } => 0,
                }
        });
        let retained_bytes = std::mem::size_of::<Self>()
            + metadata.source_asset.len()
            + annotation_bytes.sum::<usize>()
            + display.as_ref().map_or(0, |handle| match handle {
                Handle::Rgba { pixels, .. } => pixels.len(),
                _ => 0,
            });
        Self {
            metadata,
            size,
            display,
            pixels,
            retained_bytes,
        }
    }
}

impl EditorPage {
    pub(super) fn reserved_pixels(&self) -> u64 {
        let current = crate::app::pages::display_pixels(&self.metadata);
        self.versions.values().fold(current, |largest, version| {
            largest.max(crate::app::pages::display_pixels(&version.metadata))
        })
    }

    fn version(&self) -> PageVersion {
        PageVersion::new(
            self.metadata.clone(),
            self.size,
            if self.metadata.source_pdf.is_some() {
                None
            } else {
                self.image.as_ref().and_then(|image| image.display.clone())
            },
            self.image.as_ref().map_or(self.size, |image| image.size),
        )
    }

    pub(in crate::app) fn accept_correction(
        &mut self,
        correction: PageCorrection,
        display: Handle,
    ) -> Result<usize, String> {
        let old_correction = PageCorrection::from(&self.metadata);
        if old_correction == correction {
            return Ok(0);
        }
        let source_width = u32::try_from(self.metadata.source_pixel_width)
            .map_err(|error| error.to_string())?;
        let source_height = u32::try_from(self.metadata.source_pixel_height)
            .map_err(|error| error.to_string())?;
        let (width, height) =
            corrected_dimensions(source_width, source_height, correction)
                .map_err(|error| error.to_string())?;
        if !matches!(&display, Handle::Rgba { width: w, height: h, .. }
            if (*w, *h) == (width, height))
        {
            return Err("Corrected preview dimensions do not match.".into());
        }
        #[allow(clippy::cast_precision_loss)]
        let pixels = Size::new(width as f32, height as f32);
        let size = Size::new(612.0, 612.0 * pixels.height / pixels.width);
        let mapping = PageMapping::new(
            source_width,
            source_height,
            old_correction,
            correction,
        )
        .map_err(|error| error.to_string())?;
        let pdf = self.metadata.source_pdf.is_some();
        let (turns, stroke_scale) = if pdf {
            let (old_width, _) = corrected_dimensions(
                source_width,
                source_height,
                old_correction,
            )
            .map_err(|error| error.to_string())?;
            // Both editor pages are 612 units wide. The PDF span covered by
            // those units changes with a crop or a quarter turn.
            #[allow(clippy::cast_precision_loss)]
            let scale = old_width as f32 / pixels.width;
            let turns = correction.rotation_quarter_turns.rem_euclid(4)
                - old_correction.rotation_quarter_turns.rem_euclid(4);
            (turns, scale)
        } else {
            (0, 1.0)
        };
        let staged = self
            .annotations
            .prepare_mapped_page_change(size, turns, stroke_scale, |center| {
                mapping.placement(center)
            })
            .ok_or(concat!(
                "Correction exceeds supported annotation sizes ",
                "(text: 6–144 pt)."
            ))?;
        let metadata = encode_corrected_editor_page(
            &self.metadata,
            staged.annotations(),
            correction,
        )
        .map_err(|error| error.to_string())?;
        if !self.annotations.fits_storage_page(&metadata) {
            return Err("Page edit exceeds the project storage budget.".into());
        }
        let old = self.version();
        let old_context = self.annotations.page_context();
        let context =
            self.versions.last_key_value().map_or(1, |(key, _)| key + 1);
        let moved = self
            .annotations
            .commit_page_change(staged, context)
            .ok_or("Page edit is stale; current page kept.")?;
        self.versions.entry(old_context).or_insert(old);
        let (stored, preview) = if pdf {
            (None, Some(display))
        } else {
            (Some(display), None)
        };
        self.versions
            .insert(context, PageVersion::new(metadata, size, stored, pixels));
        self.restore_version(preview)?;
        self.prune_versions();
        Ok(moved)
    }

    fn restore_version(
        &mut self,
        preview: Option<Handle>,
    ) -> Result<(), String> {
        let version = self
            .versions
            .get(&self.annotations.page_context())
            .ok_or("Page history is unavailable; current page kept.")?;
        self.metadata.clone_from(&version.metadata);
        self.size = version.size;
        if self.metadata.source_pdf.is_some() {
            // The PDF is the source for every history step. Regenerate its
            // page after undo/redo instead of retaining full raster versions.
            self.pdf_thumbnail = None;
            self.pdf_preview_error = None;
            if let Some(preview) = preview
                && let Some(image) = &mut self.image
            {
                image.display = Some(preview);
                image.size = version.pixels;
            } else {
                self.image = None;
            }
        } else if let Some(image) = &mut self.image {
            image.display.clone_from(&version.display);
            image.size = version.pixels;
        }
        Ok(())
    }

    pub(in crate::app) fn history(
        &mut self,
        redo: bool,
    ) -> Result<bool, String> {
        let context = self.annotations.page_context();
        let changed = if redo {
            self.annotations.redo()
        } else {
            self.annotations.undo()
        };
        if changed
            && context != self.annotations.page_context()
            && let Err(error) = self.restore_version(None)
        {
            if redo {
                self.annotations.undo();
            } else {
                self.annotations.redo();
            }
            return Err(error);
        }
        self.prune_versions();
        Ok(changed)
    }

    pub(in crate::app) fn prune_versions(&mut self) {
        self.limit_history(64 * 1024 * 1024);
    }

    pub(super) fn history_bytes(&self) -> usize {
        let current = self.annotations.page_context();
        self.annotations.history_bytes()
            + self
                .versions
                .iter()
                .filter(|(context, _)| **context != current)
                .map(|(_, version)| version.retained_bytes)
                .sum::<usize>()
    }

    pub(super) fn limit_history(&mut self, limit: usize) {
        loop {
            self.versions.retain(|context, _| {
                self.annotations.uses_page_context(*context)
            });
            if self.history_bytes() <= limit
                || !self.annotations.drop_oldest_history()
            {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_history_releases_inactive_versions_and_keeps_current_state() {
        let mut pages = super::super::Pages::default();
        pages.items.push(EditorPage::default());
        for page in &mut pages.items {
            let change =
                page.annotations.prepare_page_change(page.size).unwrap();
            page.annotations.commit_page_change(change, 1).unwrap();
            let mut old = page.version();
            old.retained_bytes = 24 * 1024;
            page.versions.insert(0, old);
            page.versions.insert(1, page.version());
        }
        pages.active = 1;
        let budget = 32 * 1024;
        pages.limit_history(budget);
        assert_eq!(pages.items[0].versions.len(), 1);
        assert_eq!(pages.items[0].annotations.page_context(), 1);
        assert!(pages.current().annotations.can_undo());
        assert!(pages.current_mut().history(false).unwrap());
        pages.limit_history(budget);
        assert!(pages.current_mut().history(true).unwrap());
        pages.limit_history(budget);
        assert!(
            pages.iter().map(EditorPage::history_bytes).sum::<usize>()
                <= budget
        );
    }

    #[test]
    fn oversized_old_page_version_prunes_undo_and_its_pixels() {
        let mut page = EditorPage::default();
        let staged = page.annotations.prepare_page_change(page.size).unwrap();
        page.annotations.commit_page_change(staged, 1).unwrap();
        let mut old = page.version();
        old.retained_bytes = 65 * 1024 * 1024;
        page.versions.insert(0, old);
        page.versions.insert(1, page.version());

        page.prune_versions();

        assert!(!page.annotations.can_undo());
        assert_eq!(page.versions.len(), 1);
        assert!(page.versions.contains_key(&1));
    }
}
