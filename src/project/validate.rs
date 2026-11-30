use super::archive::ProjectLoadError;
use super::model::{
    AffineTransform, NormalizedPoint, NormalizedRect, Project,
    ProjectAnnotation, ProjectPage, ProjectShapeKind,
};
use crate::annotations::{
    LineKind, MAXIMUM_ANNOTATIONS_PER_PAGE, MAXIMUM_INK_POINTS,
    MAXIMUM_STORED_STROKE_WIDTH, MAXIMUM_TEXT_LENGTH,
    MINIMUM_STORED_STROKE_WIDTH, linear_bounds,
};
use crate::correction::{PageCorrection, corrected_dimensions};
use crate::geometry::{Point, Size};
use std::collections::HashSet;

pub(super) const MAXIMUM_IMAGE_BYTES: u64 = 100 * 1024 * 1024;
pub(super) const MAXIMUM_IMAGE_PIXELS: i64 = 50_000_000;
pub const MAXIMUM_PROJECT_PIXELS: u64 = 200_000_000;
pub const MAXIMUM_PAGES: usize = 100;
pub const MAXIMUM_RASTER_PAGES: usize = 20;

pub(super) fn validate_project(
    project: &Project,
) -> Result<(), ProjectLoadError> {
    if !(1..=3).contains(&project.schema_version) {
        return invalid(if project.schema_version > 3 {
            "Project needs a newer FastFill version."
        } else {
            "Project schema is unsupported."
        });
    }
    if project.pages.len() > MAXIMUM_PAGES {
        return invalid("A project may contain at most 100 pages.");
    }
    if project
        .pages
        .iter()
        .filter(|p| p.source_pdf.is_none())
        .count()
        > MAXIMUM_RASTER_PAGES
    {
        return invalid(
            "A project may contain at most 20 image or blank pages.",
        );
    }
    if utf16_len(&project.title) > 200 {
        return invalid("Project title is too long.");
    }

    let mut page_ids = HashSet::new();
    let mut asset_names = HashSet::new();
    let mut source_pixels = 0_u64;
    let mut display_pixels = 0_u64;
    for page in &project.pages {
        if !page_ids.insert(page.id) {
            return invalid("Page IDs must be unique.");
        }
        if !asset_names.insert(&page.source_asset) {
            return invalid("Page image assets must be unique.");
        }
        if project.schema_version == 1 && page.brightness != 0 {
            return invalid("Brightness requires schema-v2 or newer.");
        }
        if project.schema_version < 3 && page.source_pdf.is_some() {
            return invalid("PDF sources require schema-v3 or newer.");
        }
        validate_page(page)?;
        if page.source_pdf.is_some() {
            continue;
        }
        source_pixels += u64::try_from(page.source_pixel_width).unwrap()
            * u64::try_from(page.source_pixel_height).unwrap();
        let (width, height) = corrected_dimensions(
            u32::try_from(page.source_pixel_width).unwrap(),
            u32::try_from(page.source_pixel_height).unwrap(),
            PageCorrection::from(page),
        )
        .map_err(|error| ProjectLoadError::Invalid(error.to_string()))?;
        display_pixels += u64::from(width) * u64::from(height);
        if source_pixels > MAXIMUM_PROJECT_PIXELS
            || display_pixels > MAXIMUM_PROJECT_PIXELS
        {
            return invalid("Project images exceed the 200-megapixel limit.");
        }
    }
    Ok(())
}

pub(super) fn validate_page(
    page: &ProjectPage,
) -> Result<(), ProjectLoadError> {
    validate_asset_name(&page.source_asset)?;
    if page.source_pixel_width <= 0
        || page.source_pixel_height <= 0
        || i64::from(page.source_pixel_width)
            * i64::from(page.source_pixel_height)
            > MAXIMUM_IMAGE_PIXELS
    {
        return invalid("Image dimensions exceed the 50-megapixel limit.");
    }
    validate_crop(page)?;
    if !(0..=3).contains(&page.rotation_quarter_turns) {
        return invalid("Page rotation is invalid.");
    }
    // Validate the output as well as the source before decoding image data.
    corrected_dimensions(
        u32::try_from(page.source_pixel_width).expect("positive dimension"),
        u32::try_from(page.source_pixel_height).expect("positive dimension"),
        PageCorrection::from(page),
    )
    .map_err(|error| ProjectLoadError::Invalid(error.to_string()))?;
    if page.annotations.len() > MAXIMUM_ANNOTATIONS_PER_PAGE {
        return invalid("Page annotations are too numerous.");
    }

    let mut annotation_ids = HashSet::new();
    for annotation in &page.annotations {
        let (id, _, _) = annotation.common();
        if !annotation_ids.insert(id) {
            return invalid("Annotation IDs must be unique per page.");
        }
        validate_annotation(annotation, page)?;
    }
    Ok(())
}

fn validate_crop(page: &ProjectPage) -> Result<(), ProjectLoadError> {
    if !page.crop.is_valid() {
        return invalid(
            "Crop corners must be finite, inside the page, and convex.",
        );
    }
    Ok(())
}

fn validate_annotation(
    annotation: &ProjectAnnotation,
    page: &ProjectPage,
) -> Result<(), ProjectLoadError> {
    let (_, stroke_width, transform) = annotation.common();
    if !(MINIMUM_STORED_STROKE_WIDTH..=MAXIMUM_STORED_STROKE_WIDTH)
        .contains(&stroke_width)
    {
        return invalid("Annotation stroke width is invalid.");
    }
    validate_transform(transform)?;

    match annotation {
        ProjectAnnotation::Freehand { points, .. } => {
            if points.is_empty()
                || points.len() > MAXIMUM_INK_POINTS
                || points.iter().any(|point| !finite_point(*point))
            {
                return invalid("Freehand annotation points are invalid.");
            }
        }
        ProjectAnnotation::Text {
            text,
            bounds,
            font_size,
            font_family,
            maximum_width,
            ..
        } => {
            if utf16_len(text) > MAXIMUM_TEXT_LENGTH {
                return invalid("Text annotation is too long.");
            }
            if !font_size.is_finite() || !(6.0..=144.0).contains(font_size) {
                return invalid("Text annotation font size is invalid.");
            }
            if font_family.trim().is_empty() || utf16_len(font_family) > 100 {
                return invalid("Text annotation font family is invalid.");
            }
            if !maximum_width.is_finite()
                || *maximum_width <= 0.0
                || *maximum_width > 1.0
            {
                return invalid("Text annotation maximum width is invalid.");
            }
            if !finite_rect(*bounds)
                || bounds.width <= 0.0
                || bounds.height <= 0.0
            {
                return invalid("Text annotation bounds are invalid.");
            }
        }
        ProjectAnnotation::Shape { start, end, .. } => {
            if !finite_point(*start) || !finite_point(*end) {
                return invalid("Shape annotation geometry is invalid.");
            }
        }
    }

    let bounds = annotation.bounds();
    if !finite_rect(bounds) {
        return invalid("Annotation geometry is invalid.");
    }
    validate_render_range(annotation, page, bounds, transform)?;

    let transformed = transformed_bounds(bounds, transform)?;
    if outside_page(transformed)
        && outside_page(painted_bounds(annotation, page, bounds, transform)?)
    {
        return invalid("Annotation must be at least partly on the page.");
    }
    Ok(())
}

fn outside_page(bounds: NormalizedRect) -> bool {
    bounds.right() < 0.0
        || bounds.bottom() < 0.0
        || bounds.x > 1.0
        || bounds.y > 1.0
}

fn painted_bounds(
    annotation: &ProjectAnnotation,
    page: &ProjectPage,
    mut bounds: NormalizedRect,
    transform: AffineTransform,
) -> Result<NormalizedRect, ProjectLoadError> {
    let (width, height) = corrected_dimensions(
        u32::try_from(page.source_pixel_width).expect("validated width"),
        u32::try_from(page.source_pixel_height).expect("validated height"),
        PageCorrection::from(page),
    )
    .map_err(|error| ProjectLoadError::Invalid(error.to_string()))?;
    // Strokes use editor points, independent of source resolution and crop.
    #[allow(clippy::cast_precision_loss)]
    let size = Size::new(612.0, 612.0 * height as f32 / width as f32);
    let (_, stroke_width, _) = annotation.common();
    match annotation {
        ProjectAnnotation::Freehand { .. } => {
            bounds.x -= stroke_width / (2.0 * size.width);
            bounds.y -= stroke_width / (2.0 * size.height);
            bounds.width += stroke_width / size.width;
            bounds.height += stroke_width / size.height;
            transformed_bounds(bounds, transform)
        }
        ProjectAnnotation::Shape {
            shape, start, end, ..
        } if matches!(
            shape,
            ProjectShapeKind::Line | ProjectShapeKind::Arrow
        ) =>
        {
            let point = |point| {
                let point = transform.apply(point);
                Point::new(point.x * size.width, point.y * size.height)
            };
            let bounds = linear_bounds(
                if *shape == ProjectShapeKind::Line {
                    LineKind::Line
                } else {
                    LineKind::Arrow
                },
                point(*start),
                point(*end),
                stroke_width,
            );
            let bounds = NormalizedRect {
                x: bounds.x / size.width,
                y: bounds.y / size.height,
                width: bounds.width / size.width,
                height: bounds.height / size.height,
            };
            if !finite_rect(bounds) {
                return invalid("Annotation geometry is invalid.");
            }
            Ok(bounds)
        }
        _ => transformed_bounds(bounds, transform),
    }
}

fn validate_transform(
    transform: AffineTransform,
) -> Result<(), ProjectLoadError> {
    let values = [
        transform.m11,
        transform.m12,
        transform.m21,
        transform.m22,
        transform.m31,
        transform.m32,
    ];
    let determinant =
        transform.m11 * transform.m22 - transform.m12 * transform.m21;
    if values.iter().any(|value| !value.is_finite())
        || !determinant.is_finite()
        || determinant == 0.0
        || !inverse_is_finite(transform, determinant)
    {
        return invalid("Annotation transform is invalid.");
    }
    Ok(())
}

fn validate_render_range(
    annotation: &ProjectAnnotation,
    page: &ProjectPage,
    bounds: NormalizedRect,
    transform: AffineTransform,
) -> Result<(), ProjectLoadError> {
    let width = f64::from(page.source_pixel_width);
    let height = f64::from(page.source_pixel_height);
    let mut points = bounds.corners().to_vec();
    match annotation {
        ProjectAnnotation::Freehand {
            points: ink_points, ..
        } => points.extend_from_slice(ink_points),
        ProjectAnnotation::Shape { start, end, .. } => {
            points.extend([*start, *end]);
        }
        ProjectAnnotation::Text { .. } => {}
    }
    if points.iter().any(|point| {
        !renderable(*point, width, height)
            || !renderable(transform.apply(*point), width, height)
    }) {
        return invalid("Annotation exceeds the renderer's numeric range.");
    }
    if let ProjectAnnotation::Shape {
        shape: ProjectShapeKind::Arrow,
        start,
        end,
        ..
    } = annotation
    {
        let delta_x = f64::from(end.x - start.x) * width;
        let delta_y = f64::from(end.y - start.y) * height;
        let squared = delta_x * delta_x + delta_y * delta_y;
        if !delta_x.is_finite()
            || !delta_y.is_finite()
            || !squared.is_finite()
            || squared > f64::from(f32::MAX)
        {
            return invalid("Arrow exceeds the renderer's numeric range.");
        }
    }
    Ok(())
}

fn inverse_is_finite(transform: AffineTransform, determinant: f32) -> bool {
    [
        transform.m22 / determinant,
        -transform.m12 / determinant,
        -transform.m21 / determinant,
        transform.m11 / determinant,
        (transform.m21 * transform.m32 - transform.m31 * transform.m22)
            / determinant,
        (transform.m31 * transform.m12 - transform.m11 * transform.m32)
            / determinant,
    ]
    .iter()
    .all(|value| value.is_finite())
}

fn transformed_bounds(
    bounds: NormalizedRect,
    transform: AffineTransform,
) -> Result<NormalizedRect, ProjectLoadError> {
    let corners = bounds.corners().map(|point| transform.apply(point));
    if corners.iter().any(|point| !finite_point(*point)) {
        return invalid("Annotation transform is invalid.");
    }
    let min_x = corners
        .iter()
        .map(|point| point.x)
        .fold(f32::INFINITY, f32::min);
    let min_y = corners
        .iter()
        .map(|point| point.y)
        .fold(f32::INFINITY, f32::min);
    let max_x = corners
        .iter()
        .map(|point| point.x)
        .fold(f32::NEG_INFINITY, f32::max);
    let max_y = corners
        .iter()
        .map(|point| point.y)
        .fold(f32::NEG_INFINITY, f32::max);
    Ok(NormalizedRect {
        x: min_x,
        y: min_y,
        width: max_x - min_x,
        height: max_y - min_y,
    })
}

fn renderable(point: NormalizedPoint, width: f64, height: f64) -> bool {
    let x = f64::from(point.x) * width;
    let y = f64::from(point.y) * height;
    point.x.is_finite()
        && point.y.is_finite()
        && x.is_finite()
        && y.is_finite()
        && x.abs() <= f64::from(f32::MAX)
        && y.abs() <= f64::from(f32::MAX)
}

fn finite_point(point: NormalizedPoint) -> bool {
    point.x.is_finite() && point.y.is_finite()
}

fn finite_rect(rectangle: NormalizedRect) -> bool {
    rectangle.x.is_finite()
        && rectangle.y.is_finite()
        && rectangle.width.is_finite()
        && rectangle.height.is_finite()
        && rectangle.right().is_finite()
        && rectangle.bottom().is_finite()
}

pub(super) fn validate_asset_name(name: &str) -> Result<(), ProjectLoadError> {
    if name.trim().is_empty()
        || name.ends_with(['.', ' '])
        || name.contains(['/', '\\'])
        || name.contains("..")
        || name.chars().any(|character| {
            character.is_control()
                || matches!(character, '<' | '>' | ':' | '"' | '|' | '?' | '*')
        })
    {
        return invalid("Page asset name is invalid.");
    }
    let Some((_, extension)) = name.rsplit_once('.') else {
        return invalid("Page asset type is unsupported.");
    };
    let stem = name
        .split_once('.')
        .map_or(name, |(stem, _)| stem)
        .to_ascii_uppercase();
    let bytes = stem.as_bytes();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || bytes.len() == 4
            && (bytes.starts_with(b"COM") || bytes.starts_with(b"LPT"))
            && matches!(bytes[3], b'1'..=b'9')
    {
        return invalid("Page asset name is invalid.");
    }
    if !matches!(
        extension.to_ascii_lowercase().as_str(),
        "jpg" | "jpeg" | "png"
    ) {
        return invalid("Page asset type is unsupported.");
    }
    Ok(())
}

fn utf16_len(value: &str) -> usize {
    value.encode_utf16().count()
}

fn invalid<T>(message: &str) -> Result<T, ProjectLoadError> {
    Err(ProjectLoadError::Invalid(message.into()))
}
