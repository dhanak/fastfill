//! One correction job at a time; native CPU work never runs in UI updates.

use super::{Event, Message};
use fastfill::correction::{
    PageCorrection, correct_image, corrected_dimensions,
};
use fastfill::document_detection::{DocumentDetection, detect_document};
use fastfill::form_snap::CornerFeatures;
use fastfill::image_input::decode_image;
use fastfill::project::CropQuad;
use iced::Task;
use iced::advanced::graphics::core::Bytes;
use iced::widget::image::Handle;
use image::RgbaImage;
use std::sync::{Arc, OnceLock};

#[derive(Debug)]
pub(super) struct Original {
    pub(super) pixels: Arc<RgbaImage>,
    pub(super) handle: Handle,
    pub(super) corners: Result<CornerFeatures, String>,
    pub(super) framing: OnceLock<Result<DocumentDetection, String>>,
}

struct SharedPixels(Arc<RgbaImage>);

impl AsRef<[u8]> for SharedPixels {
    fn as_ref(&self) -> &[u8] {
        self.0.as_raw()
    }
}

#[derive(Clone, Debug)]
pub(super) enum Input {
    Image(Handle),
    Decoded(Arc<Original>),
    Cached(Arc<Preview>),
    Frame(Arc<Original>),
}

#[derive(Debug)]
pub(crate) struct Preview {
    pub(super) settings: PageCorrection,
    pub(super) original: Arc<Original>,
    pub(super) frame: Handle,
    pub(super) handle: Handle,
    pub(super) comparison: Handle,
    pub(super) notice: Option<String>,
}

pub(super) fn build(
    input: Input,
    mut settings: PageCorrection,
) -> Result<Arc<Preview>, String> {
    let framing = matches!(&input, Input::Frame(_));
    let previous = match &input {
        Input::Cached(preview) => Some(preview.clone()),
        _ => None,
    };
    let original = match input {
        Input::Decoded(original) | Input::Frame(original) => original,
        Input::Cached(preview) => preview.original.clone(),
        Input::Image(handle) => {
            let pixels = match &handle {
                Handle::Bytes(_, bytes) => decode_image(bytes.as_ref())
                    .map_err(|error| error.to_string())?
                    .1
                    .into_rgba8(),
                Handle::Rgba {
                    width,
                    height,
                    pixels,
                    ..
                } => {
                    corrected_dimensions(*width, *height, settings)
                        .map_err(|error| error.to_string())?;
                    RgbaImage::from_raw(
                        *width,
                        *height,
                        pixels.as_ref().to_vec(),
                    )
                    .ok_or("Original image pixels are invalid.")?
                }
                Handle::Path(_, _) => {
                    return Err("Original image is not loaded.".into());
                }
            };
            let pixels = Arc::new(pixels);
            let handle = Handle::from_rgba(
                pixels.width(),
                pixels.height(),
                Bytes::from_owner(SharedPixels(pixels.clone())),
            );
            let corners = CornerFeatures::analyze(&pixels)
                .map_err(|error| error.to_string());
            Arc::new(Original {
                pixels,
                handle,
                corners,
                framing: OnceLock::new(),
            })
        }
    };
    let notice = framing.then(|| reframe(&original, &mut settings));
    let handle = corrected_handle(&original, settings)?;
    let geometry = PageCorrection {
        crop: settings.crop,
        rotation_quarter_turns: settings.rotation_quarter_turns,
        ..PageCorrection::default()
    };
    let comparison = if settings == geometry {
        handle.clone()
    } else if let Some(cached) = previous.as_ref().filter(|cached| {
        cached.settings.crop == geometry.crop
            && cached.settings.rotation_quarter_turns
                == geometry.rotation_quarter_turns
    }) {
        cached.comparison.clone()
    } else {
        corrected_handle(&original, geometry)?
    };
    // Rotating the canvas image rotates GPU atlas tiles independently.
    // Rotate the full raster before the renderer splits it into tiles.
    let turns = settings.rotation_quarter_turns.rem_euclid(4);
    let frame = if turns == 0 {
        original.handle.clone()
    } else if geometry.crop == CropQuad::default() {
        comparison.clone()
    } else if let Some(cached) = previous.filter(|cached| {
        cached.settings.rotation_quarter_turns.rem_euclid(4) == turns
    }) {
        cached.frame.clone()
    } else {
        corrected_handle(
            &original,
            PageCorrection {
                rotation_quarter_turns: turns,
                ..PageCorrection::default()
            },
        )?
    };
    Ok(Arc::new(Preview {
        settings,
        original,
        frame,
        handle,
        comparison,
        notice,
    }))
}

fn corrected_handle(
    original: &Original,
    settings: PageCorrection,
) -> Result<Handle, String> {
    if settings == PageCorrection::default() {
        return Ok(original.handle.clone());
    }
    let pixels = correct_image(&original.pixels, settings)
        .map_err(|error| error.to_string())?;
    Ok(Handle::from_rgba(
        pixels.width(),
        pixels.height(),
        pixels.into_raw(),
    ))
}

fn reframe(original: &Original, settings: &mut PageCorrection) -> String {
    let detection = original.framing.get_or_init(|| {
        detect_document(&original.pixels).map_err(|error| error.to_string())
    });
    let detection = match detection {
        Ok(detection) => detection,
        Err(error) => {
            return format!(
                "Auto frame unavailable ({error}). \
                 Crop unchanged; adjust corners manually."
            );
        }
    };
    let crop = detection
        .corners
        .or(detection.candidate_corners.filter(|_| {
            // Retain the legacy manual-review cutoff, not live acceptance.
            detection.confidence >= 0.45
        }));
    let Some(crop) = crop else {
        return "No likely document frame found. Crop unchanged; \
                adjust corners manually."
            .into();
    };
    let proposed = PageCorrection { crop, ..*settings };
    if corrected_dimensions(
        original.pixels.width(),
        original.pixels.height(),
        proposed,
    )
    .is_err()
    {
        return "Detected crop is unusable. Crop unchanged; \
                adjust corners manually."
            .into();
    }
    *settings = proposed;
    if detection.corners.is_some() {
        "Frame suggested. Check all four corners before accepting.".into()
    } else {
        "Low-confidence frame suggested. Check or adjust every corner.".into()
    }
}

pub(super) fn task(
    id: u64,
    input: Input,
    settings: PageCorrection,
) -> Task<Message> {
    Task::perform(
        async move {
            #[cfg(not(target_arch = "wasm32"))]
            {
                let (sender, receiver) =
                    iced::futures::channel::oneshot::channel();
                std::thread::Builder::new()
                    .name("fastfill-correction".into())
                    .spawn(move || {
                        let result = std::panic::catch_unwind(
                            std::panic::AssertUnwindSafe(|| {
                                build(input, settings)
                            }),
                        )
                        .unwrap_or_else(|_| {
                            Err("Correction worker failed.".into())
                        });
                        let _ = sender.send(result);
                    })
                    .map_err(|error| {
                        format!("Could not start correction: {error}")
                    })?;
                receiver
                    .await
                    .map_err(|_| "Correction worker stopped.".to_string())?
            }
            #[cfg(target_arch = "wasm32")]
            {
                // No browser worker runtime yet, as with PDF import.
                build(input, settings)
            }
        },
        move |result| Message::PageEdit(Event::Ready(id, result)),
    )
}
