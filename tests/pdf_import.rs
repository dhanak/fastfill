#![cfg(feature = "pdf-import")]

use fastfill::pdf_import::{
    MAX_PDF_BYTES, PdfImportError, PdfPreview, PdfStage, fit_raster_sizes,
    inspect_previews, open_pdf, raster_pdf_page, raster_size,
    validate_pdf_length,
};
use std::fmt::Write;
use std::future::{Future, poll_fn};
use std::task::{Context, Poll, Waker};

fn inspect(
    source: Vec<u8>,
    available: usize,
) -> Result<Vec<PdfPreview>, PdfImportError> {
    let mut task =
        std::pin::pin!(inspect_previews(source, available, async |_, _, _| {
            true
        },));
    let Poll::Ready(result) =
        task.as_mut().poll(&mut Context::from_waker(Waker::noop()))
    else {
        panic!("this callback does not yield");
    };
    result
}

#[test]
fn raster_limits_check_geometry_and_fit_the_export_budget() {
    assert!(validate_pdf_length(0).is_err());
    assert!(validate_pdf_length(MAX_PDF_BYTES + 1).is_err());
    assert_eq!(raster_size(612.0, 792.0).unwrap(), (2_550, 3_300));
    assert_eq!(raster_size(72.01, 144.01).unwrap(), (301, 601));
    for size in [
        (0.0, 72.0),
        (-1.0, 72.0),
        (72.0, f32::INFINITY),
        (f32::NAN, 72.0),
        (1e8, 72.0),
        (10_000.0, 10_000.0),
    ] {
        assert!(raster_size(size.0, size.1).is_err());
    }
    let pages = std::iter::repeat_n((1190.64, 1683.12), 9);
    assert_eq!(fit_raster_sizes(&pages, 200_000_000).unwrap().1, 239);
    assert!(fit_raster_sizes(&pages, 5_000).is_none());
}

#[test]
fn thumbnail_import_yields_and_rechecks_cancellation_at_each_stage() {
    use std::cell::RefCell;
    let source = pdf(&[(72.0, 72.0, "", "1 0 0 rg 0 0 36 36 re f")]);
    let expected = [
        (0, 0, PdfStage::Parsing),
        (0, 1, PdfStage::Ready),
        (0, 1, PdfStage::Interpreting),
        (0, 1, PdfStage::Rasterizing),
        (1, 1, PdfStage::Ready),
    ];
    for cancel_at in [
        None,
        Some(expected[0]),
        Some(expected[3]),
        Some(expected[4]),
    ] {
        let observed = RefCell::new(Vec::new());
        let task =
            inspect_previews(source.clone(), 20, async |done, total, stage| {
                let step = (done, total, stage);
                observed.borrow_mut().push(step);
                let mut yielded = false;
                poll_fn(|context| {
                    if std::mem::replace(&mut yielded, true) {
                        Poll::Ready(cancel_at != Some(step))
                    } else {
                        context.waker().wake_by_ref();
                        Poll::Pending
                    }
                })
                .await
            });
        let mut task = std::pin::pin!(task);
        let mut context = Context::from_waker(Waker::noop());
        let mut checkpoints = 0;
        loop {
            match task.as_mut().poll(&mut context) {
                Poll::Pending => {
                    checkpoints += 1;
                    assert_eq!(*observed.borrow(), expected[..checkpoints]);
                }
                Poll::Ready(result) => {
                    if let Some(step) = cancel_at {
                        assert!(
                            result
                                .unwrap_err()
                                .to_string()
                                .contains("canceled")
                        );
                        assert_eq!(observed.borrow().last(), Some(&step));
                    } else {
                        let pages = result.unwrap();
                        assert_eq!(
                            pages[0].thumbnail.get_pixel(10, 150).0,
                            [255, 0, 0, 255]
                        );
                        assert_eq!(checkpoints, expected.len());
                    }
                    break;
                }
            }
        }
    }
}

#[test]
fn rejects_corrupt_empty_and_over_capacity_documents() {
    assert!(inspect(b"not a PDF".to_vec(), 20).is_err());
    assert!(inspect(pdf(&[]), 20).is_err());
    let pages = [(72.0, 72.0, "", ""); 21];
    assert!(
        inspect(pdf(&pages), 20)
            .unwrap_err()
            .to_string()
            .contains("room")
    );
    assert!(inspect(pdf(&pages[..1]), 0).is_err());
}

#[test]
fn preview_and_page_raster_preserve_order_geometry_and_background() {
    let source = pdf(&[
        (72.0, 144.0, "", "1 0 0 rg 0 0 36 36 re f"),
        (72.0, 144.0, "/Rotate 90", "0 0 1 rg 0 0 72 144 re f"),
        (
            144.0,
            144.0,
            "/CropBox [36 36 108 108] /UserUnit 2",
            "0 1 0 rg 36 36 72 72 re f",
        ),
    ]);
    let pages = inspect(source.clone(), 20).unwrap();
    let pdf = open_pdf(source).unwrap();
    for (index, (page, size, color)) in [
        (&pages[0], (300, 600), [255, 0, 0, 255]),
        (&pages[1], (600, 300), [0, 0, 255, 255]),
        (&pages[2], (600, 600), [0, 255, 0, 255]),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(page.dimensions, size);
        let image = raster_pdf_page(&pdf, index, size).unwrap();
        assert_eq!(image.get_pixel(20, size.1 - 20).0, color);
        assert_eq!(
            page.thumbnail.get_pixel(4, page.thumbnail.height() - 4).0,
            color,
        );
        if index == 0 {
            assert_eq!(image.get_pixel(size.0 - 20, 20).0, [255; 4]);
        }
    }
}

#[test]
fn rejects_invalid_geometry_and_reports_page_renderer_warnings() {
    for pages in [
        [(72.0, 72.0, "", ""), (1e8, 72.0, "", "")],
        [(72.0, 72.0, "", ""), (72.0, 72.0, "/UserUnit 0", "")],
        [
            (72.0, 72.0, "", ""),
            (72.0, 72.0, "/CropBox [0 0 0 72]", ""),
        ],
    ] {
        assert!(inspect(pdf(&pages), 20).is_err());
    }
    let source = pdf(&[
        (72.0, 72.0, "", ""),
        (
            72.0,
            72.0,
            "/Annots [<< /Subtype /Widget /Rect [0 0 36 36] /AP << >> >>]",
            "",
        ),
    ]);
    assert!(
        inspect(source, 20)
            .unwrap_err()
            .to_string()
            .contains("page 2")
    );
}

#[test]
fn previews_render_standard_fonts_and_the_printable_sample_form() {
    for source in [
        pdf(&[(
            144.0,
            72.0,
            "",
            "0 g BT /F1 16 Tf 10 36 Td (Printed form) Tj ET",
        )]),
        include_bytes!("../docs/samples/fastfill-camera-sample-form.pdf")
            .to_vec(),
    ] {
        let pages = inspect(source, 20).unwrap();
        assert_eq!(pages.len(), 1);
        let image = &pages[0].thumbnail;
        assert_eq!(image.width().max(image.height()), 160);
        assert!(image.pixels().any(|p| p.0[..3].iter().all(|c| *c < 64)));
    }
}

// Minimal standards-compliant fixture builder; no extra test dependencies.
fn pdf(pages: &[(f32, f32, &str, &str)]) -> Vec<u8> {
    let kids = (0..pages.len())
        .map(|i| format!("{} 0 R", 4 + 2 * i))
        .collect::<Vec<_>>()
        .join(" ");
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", pages.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
    ];
    for (index, (width, height, extra, content)) in pages.iter().enumerate() {
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R \
            /MediaBox [0 0 {width} {height}] {extra} \
            /Resources << /Font << /F1 3 0 R >> >> \
            /Contents {} 0 R >>",
            5 + 2 * index
        ));
        objects.push(format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ));
    }
    let mut file = "%PDF-1.4\n".to_owned();
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(file.len());
        write!(file, "{} 0 obj\n{object}\nendobj\n", index + 1).unwrap();
    }
    let xref = file.len();
    write!(file, "xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1)
        .unwrap();
    for offset in offsets {
        writeln!(file, "{offset:010} 00000 n ").unwrap();
    }
    write!(
        file,
        "trailer\n<< /Size {} /Root 1 0 R >>\n\
        startxref\n{xref}\n%%EOF\n",
        objects.len() + 1
    )
    .unwrap();
    file.into_bytes()
}
