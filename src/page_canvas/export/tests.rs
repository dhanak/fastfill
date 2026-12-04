use super::*;
use fastfill::annotations::{AnnotationColor, Pointer, TextFormat, Tool};
use fastfill::correction::correct_image;
use fastfill::geometry::Point;

fn blank(size: PageSize) -> ExportPage {
    ExportPage::new(size, None, &Annotations::default())
}

#[test]
fn oversized_flattened_batches_use_the_highest_dpi_that_fits() {
    let pages: Vec<_> = (0..24)
        .map(|_| blank(PageSize::new(612.0, 792.0)))
        .collect();
    let flattened =
        raster_plan(&pages, |index| (pages[index].size, false)).unwrap();
    assert!(flattened.iter().all(|raster| {
        let raster = raster.unwrap();
        (raster.scale, raster.dimensions) == (298.0 / 72.0, (2_533, 3_278))
    }));

    let mixed =
        raster_plan(&pages, |index| (pages[index].size, index == 0)).unwrap();
    assert!(mixed[0].is_none());
    assert!(mixed[1..].iter().all(|raster| {
        let raster = raster.unwrap();
        (raster.scale, raster.dimensions) == (300.0 / 72.0, (2_550, 3_300))
    }));
}

#[test]
fn reduced_dpi_render_keeps_bottom_right_mark() {
    let size = PageSize::new(72.0, 72.0);
    let mut annotations = Annotations::default();
    annotations.set_tool(Tool::Rectangle);
    annotations.set_filled(true);
    annotations.begin(Pointer::Mouse, Point::new(54.0, 54.0), size);
    assert!(annotations.finish(Pointer::Mouse, Point::new(66.0, 66.0), false));
    let page = ExportPage::new(size, None, &annotations);
    let raster = Raster {
        dimensions: (144, 144),
        scale: 144.0 / 72.0,
    };
    let pixels =
        draw_raster(&mut software_renderer(), &page, raster, false).unwrap();
    // At 144 DPI, the mark's center at (60, 60) points is (120, 120) pixels.
    let center = 4 * (120 * 144 + 120);
    assert_eq!(&pixels[center..center + 4], &[0, 0, 0, 255]);
}

#[test]
fn tall_preserved_pdf_uses_its_physical_size_for_the_overlay() {
    use hayro_write::hayro_syntax::object::Name;

    let mut source = Pdf::new();
    let [catalog, tree, page] = [1, 2, 3].map(Ref::new);
    source.catalog(catalog).pages(tree);
    source.pages(tree).kids([page]).count(1);
    source
        .page(page)
        .parent(tree)
        .media_box(pdf_writer::Rect::new(0.0, 0.0, 216.0, 2_592.0));

    let size = PageSize::new(612.0, 7_344.0);
    let mut annotations = Annotations::default();
    annotations.set_tool(Tool::Rectangle);
    annotations.set_color(AnnotationColor::Red);
    annotations.set_filled(true);
    annotations.begin(Pointer::Mouse, Point::new(153.0, 6_120.0), size);
    annotations.finish(Pointer::Mouse, Point::new(459.0, 6_732.0), false);
    let page = ExportPage::new(size, None, &annotations).with_pdf(
        PdfPageSource {
            document: uuid::Uuid::new_v4(),
            page_index: 0,
        },
        Arc::new(source.finish()),
        PageCorrection::default(),
    );
    let bytes = iced::futures::executor::block_on(export_pdf(
        vec![page],
        false,
        async |_, _, _| true,
    ))
    .unwrap();
    let output = open_pdf(bytes).unwrap();
    let page = &output.pages()[0];
    assert_eq!(page.render_dimensions(), (216.0, 2_592.0));
    let overlay = page
        .resources()
        .get_x_object(&Name::new_unescaped(b"Image"))
        .unwrap();
    assert_eq!(overlay.dict().get::<u32>(b"Width"), Some(900));
    assert_eq!(overlay.dict().get::<u32>(b"Height"), Some(10_800));
    let pixels =
        fastfill::pdf_import::raster_pdf_page(&output, 0, (90, 1_080)).unwrap();
    let [red, green, blue, alpha] = pixels.get_pixel(45, 945).0;
    assert!(red > 180 && green < 50 && blue < 50 && alpha == 255);
    assert_eq!(pixels.get_pixel(45, 850).0, [255; 4]);
}

#[test]
fn large_preserved_overlay_uses_highest_dpi_within_image_limit() {
    let physical_size = PageSize::new(1_728.0, 2_304.0);
    let editor_size = PageSize::new(612.0, 816.0);
    let mut annotations = Annotations::default();
    annotations.set_tool(Tool::Rectangle);
    annotations.begin(Pointer::Mouse, Point::new(54.0, 54.0), editor_size);
    assert!(annotations.finish(Pointer::Mouse, Point::new(66.0, 66.0), false));
    let page = ExportPage::new(editor_size, None, &annotations);
    let rasters = raster_plan(&[page], |_| (physical_size, true)).unwrap();
    let overlay = rasters[0].unwrap();
    assert_eq!(overlay.dimensions, (6_120, 8_160));
    assert!((overlay.scale - 10.0).abs() < 0.001);
}

fn rotated_pdf_fixture(user_unit: f32) -> Vec<u8> {
    use pdf_writer::{Finish as _, Str};

    let mut source = Pdf::new();
    let [catalog, tree, page, stream, font] = [1, 2, 3, 4, 5].map(Ref::new);
    source.catalog(catalog).pages(tree);
    source.pages(tree).kids([page]).count(1);
    let mut original = source.page(page);
    original.insert(Name(b"UserUnit")).primitive(user_unit);
    original
        .parent(tree)
        .rotate(90)
        .contents(stream)
        .media_box(pdf_writer::Rect::new(0.0, 0.0, 180.0, 120.0))
        .crop_box(pdf_writer::Rect::new(12.0, 10.0, 156.0, 82.0));
    original.resources().fonts().pair(Name(b"F1"), font);
    original.finish();
    source.type1_font(font).base_font(Name(b"Helvetica"));
    let mut content = Content::new();
    content
        .set_fill_rgb(0.0, 1.0, 0.0)
        .rect(12.0, 10.0, 144.0, 36.0)
        .fill_nonzero()
        .set_fill_rgb(0.0, 0.0, 0.0)
        .begin_text()
        .set_font(Name(b"F1"), 12.0)
        .next_line(40.0, 58.0)
        .show(Str(b"Original form text"))
        .end_text();
    source.stream(stream, &content.finish());
    source.finish()
}

#[test]
fn preserved_pdf_keeps_rotated_content_and_places_annotations_above_it() {
    let source = rotated_pdf_fixture(1.0);
    let reference = PdfPageSource {
        document: uuid::Uuid::new_v4(),
        page_index: 0,
    };
    // Match the source's aspect in the editor, with a different point scale.
    let size = PageSize::new(144.0, 288.0);
    let mut annotations = Annotations::default();
    annotations.set_tool(Tool::Rectangle);
    annotations.set_color(AnnotationColor::Red);
    annotations.set_filled(true);
    annotations.begin(Pointer::Mouse, Point::new(30.0, 70.0), size);
    annotations.finish(Pointer::Mouse, Point::new(90.0, 170.0), false);
    let output = ExportPage::new(size, None, &annotations).with_pdf(
        reference,
        Arc::new(source.clone()),
        PageCorrection::default(),
    );
    let output = iced::futures::executor::block_on(export_pdf(
        vec![output],
        false,
        async |_, _, _| true,
    ))
    .unwrap();
    let parsed = fastfill::pdf_import::open_pdf(output.clone()).unwrap();
    assert_eq!(parsed.pages()[0].render_dimensions(), (72.0, 144.0));
    let form = parsed.pages()[0]
        .resources()
        .get_x_object(&hayro_write::hayro_syntax::object::Name::new_unescaped(
            b"Source",
        ))
        .unwrap();
    assert!(
        form.decoded()
            .unwrap()
            .windows(18)
            .any(|text| text == b"Original form text")
    );
    assert!(output.len() < 35_000, "export has {} bytes", output.len());
    let before = rasterized_pages(source).remove(0);
    let after = rasterized_pages(output).remove(0);
    assert_eq!(before.dimensions(), after.dimensions());
    for (x, y) in [(20, 30), (240, 120), (275, 440)] {
        assert_eq!(before.get_pixel(x, y), after.get_pixel(x, y));
    }
    let [r, g, b, a] = after.get_pixel(120, 180).0;
    assert!(r > 180 && g < 50 && b < 50 && a == 255);
}

#[test]
fn rectangular_crop_preserves_pdf_content_at_each_quarter_turn() {
    use fastfill::project::{CropQuad, NormalizedPoint};

    let data = Arc::new(rotated_pdf_fixture(2.0));
    let original = open_pdf(data.clone()).unwrap();
    let pixels =
        raster_pdf_page_for_export(&original, 0, PageCorrection::default())
            .unwrap();
    let reference = PdfPageSource {
        document: uuid::Uuid::new_v4(),
        page_index: 0,
    };
    let crop = CropQuad {
        top_left: NormalizedPoint { x: 0.25, y: 0.125 },
        top_right: NormalizedPoint { x: 0.875, y: 0.125 },
        bottom_right: NormalizedPoint { x: 0.875, y: 0.75 },
        bottom_left: NormalizedPoint { x: 0.25, y: 0.75 },
    };
    for turns in 0..4 {
        let correction = PageCorrection {
            crop,
            rotation_quarter_turns: turns,
            ..PageCorrection::default()
        };
        let (width, height) = if turns % 2 == 0 {
            (90.0, 180.0)
        } else {
            (180.0, 90.0)
        };
        let editor_size = PageSize::new(width * 2.0, height * 2.0);
        let mut annotations = Annotations::default();
        annotations.set_tool(Tool::Rectangle);
        annotations.set_color(AnnotationColor::Red);
        annotations.set_filled(true);
        annotations.begin(
            Pointer::Mouse,
            Point::new(width * 0.8, height * 0.8),
            editor_size,
        );
        annotations.finish(
            Pointer::Mouse,
            Point::new(width * 1.2, height * 1.2),
            false,
        );
        let page = ExportPage::new(editor_size, None, &annotations).with_pdf(
            reference,
            data.clone(),
            correction,
        );
        let bytes = iced::futures::executor::block_on(export_pdf(
            vec![page],
            false,
            async |_, _, _| true,
        ))
        .unwrap();
        let output = open_pdf(bytes).unwrap();
        let page = &output.pages()[0];
        assert_eq!(page.render_dimensions(), (width, height));
        assert!(
            page.resources()
                .get_x_object(
                    &hayro_write::hayro_syntax::object::Name::new_unescaped(
                        b"Source"
                    ),
                )
                .is_some()
        );

        let expected = correct_image(&pixels, correction).unwrap();
        let actual =
            raster_pdf_page_for_export(&output, 0, PageCorrection::default())
                .unwrap();
        let (pixel_width, pixel_height) = expected.dimensions();
        assert_eq!(actual.dimensions(), (pixel_width, pixel_height));
        for (col, row) in [(1, 1), (4, 1), (1, 4), (4, 4)] {
            let (x, y) = (pixel_width * col / 5, pixel_height * row / 5);
            assert_eq!(
                actual.get_pixel(x, y),
                expected.get_pixel(x, y),
                "rotation {turns}, pixel {x},{y}"
            );
        }
        let [red, green, blue, alpha] =
            actual.get_pixel(pixel_width / 2, pixel_height / 2).0;
        assert!(red > 180 && green < 50 && blue < 50 && alpha == 255);
    }
}

#[test]
fn filtered_pdf_export_renders_source_without_a_cached_canvas_image() {
    let corrected = blank(PageSize::new(144.0, 72.0)).with_pdf(
        PdfPageSource {
            document: uuid::Uuid::new_v4(),
            page_index: 0,
        },
        Arc::new(rotated_pdf_fixture(1.0)),
        PageCorrection {
            rotation_quarter_turns: 1,
            brightness: -10,
            ..PageCorrection::default()
        },
    );
    let output = iced::futures::executor::block_on(export_pdf(
        vec![corrected],
        false,
        async |_, _, _| true,
    ))
    .unwrap();
    let output = rasterized_pages(output).remove(0);
    assert_eq!(output.dimensions(), (600, 300));
    let [r, g, b, _] = output.get_pixel(300, 75).0;
    assert!((220..=238).contains(&g) && r < 30 && b < 30);
}

#[test]
fn export_preflights_the_entire_document_before_rendering() {
    for pages in [
        vec![],
        (0..=MAXIMUM_PAGES)
            .map(|_| blank(PageSize::new(72.0, 72.0)))
            .collect(),
        vec![blank(PageSize::new(72.0, f32::NAN))],
        vec![blank(PageSize::new(10_000.0, 10_000.0))],
        (0..12)
            .map(|_| blank(PageSize::new(4_200.0, 4_200.0)))
            .collect(),
    ] {
        let result = iced::futures::executor::block_on(export_pdf(
            pages,
            true,
            async |_, _, _| panic!("invalid document must not begin rendering"),
        ));
        assert!(result.is_err());
    }
}

#[test]
fn export_round_trips_page_order_dimensions_and_white_background() {
    let mut first = blank(PageSize::new(72.0, 144.0));
    first.image = Some(Handle::from_rgba(1, 1, vec![220, 32, 32, 255]));
    let second = blank(PageSize::new(144.0, 72.0));
    let mut progress = Vec::new();
    let pdf = iced::futures::executor::block_on(export_pdf(
        vec![first, second],
        true,
        async |done, total, stage| {
            progress.push((done, total, stage));
            true
        },
    ))
    .unwrap();
    assert_eq!(
        progress,
        [
            (0, 2, PdfStage::Rasterizing),
            (0, 2, PdfStage::Encoding),
            (1, 2, PdfStage::Ready),
            (1, 2, PdfStage::Rasterizing),
            (1, 2, PdfStage::Encoding),
            (2, 2, PdfStage::Ready),
        ]
    );
    let parsed = hayro::hayro_syntax::Pdf::new(pdf.clone()).unwrap();
    assert_eq!(parsed.pages()[0].render_dimensions(), (72.0, 144.0));
    assert_eq!(parsed.pages()[1].render_dimensions(), (144.0, 72.0));
    let pages = rasterized_pages(pdf);
    assert_eq!(pages[0].dimensions(), (300, 600));
    assert_eq!(pages[1].dimensions(), (600, 300));
    assert_eq!(pages[0].get_pixel(150, 300).0, [220, 32, 32, 255]);
    assert_eq!(pages[1].get_pixel(300, 150).0, [255; 4]);
}

#[test]
fn overflowing_source_group_falls_back_without_spending_copy_budget() {
    let data = Arc::new(rotated_pdf_fixture(1.0));
    let page = |document| {
        blank(PageSize::new(72.0, 144.0)).with_pdf(
            PdfPageSource {
                document: uuid::Uuid::from_u128(document),
                page_index: 0,
            },
            data.clone(),
            PageCorrection::default(),
        )
    };
    let mut baseline = Pdf::new();
    let mut baseline_ids = Ref::new(1);
    let mut progress = async |_, _, _| true;
    iced::futures::executor::block_on(preserved::extract(
        &[page(1), page(3)],
        &mut baseline,
        &mut baseline_ids,
        usize::MAX,
        &mut progress,
    ))
    .unwrap();

    let pages = [page(1), page(2), page(2), page(3)];
    let mut output = Pdf::new();
    let mut ids = Ref::new(1);
    let outputs = iced::futures::executor::block_on(preserved::extract(
        &pages,
        &mut output,
        &mut ids,
        baseline.len(),
        &mut progress,
    ))
    .unwrap();
    let preserved: Vec<_> = outputs
        .iter()
        .map(|page| page.background.is_some())
        .collect();
    assert_eq!(preserved, [true, false, false, true]);
    let rasters =
        raster_plan(&pages, |index| (outputs[index].size, preserved[index]))
            .unwrap();
    assert!(matches!(rasters.as_slice(), [None, Some(_), Some(_), None]));
    assert_eq!(output.len(), baseline.len());
    assert_eq!(ids, baseline_ids);
}

fn uncompressed_scan(image_height: i32) -> Arc<Vec<u8>> {
    use pdf_writer::Finish as _;

    let mut pdf = Pdf::new();
    let [catalog, tree, page, image, stream] = [1, 2, 3, 4, 5].map(Ref::new);
    let scan = Name(b"Scan");
    pdf.catalog(catalog).pages(tree);
    pdf.pages(tree).kids([page]).count(1);
    let mut pdf_page = pdf.page(page);
    pdf_page
        .parent(tree)
        .contents(stream)
        .media_box(pdf_writer::Rect::new(0.0, 0.0, 72.0, 72.0));
    pdf_page.resources().x_objects().pair(scan, image);
    pdf_page.finish();
    let image_bytes = vec![255; 64 * usize::try_from(image_height).unwrap()];
    pdf.image_xobject(image, &image_bytes)
        .width(64)
        .height(image_height)
        .bits_per_component(8)
        .color_space()
        .device_gray();
    let mut content = Content::new();
    content
        .transform([72.0, 0.0, 0.0, 72.0, 0.0, 0.0])
        .x_object(scan);
    pdf.stream(stream, &content.finish());
    Arc::new(pdf.finish())
}

#[test]
fn mixed_export_retries_once_when_rasters_exceed_cap() {
    use hayro_write::hayro_syntax::object::Name as PdfName;

    let page = |document, image_height| {
        blank(PageSize::new(72.0, 72.0)).with_pdf(
            PdfPageSource {
                document: uuid::Uuid::from_u128(document),
                page_index: 0,
            },
            uncompressed_scan(image_height),
            PageCorrection::default(),
        )
    };
    let pages = [page(1, 44), page(2, 24)];
    let limit = 4_096;
    let mut encoded = Vec::new();
    let bytes = iced::futures::executor::block_on(export_with_limit(
        &pages,
        false,
        limit,
        &mut async |done, _, phase| {
            if phase == PdfStage::Encoding {
                encoded.push(done);
            }
            true
        },
    ))
    .unwrap();
    assert_eq!(encoded, [1, 0]);
    assert!(bytes.len() <= limit);
    let output = open_pdf(bytes).unwrap();
    let form = PdfName::new_unescaped(b"Source");
    assert!(output.pages()[0].resources().get_x_object(&form).is_none());
    assert!(output.pages()[1].resources().get_x_object(&form).is_some());
}

#[test]
fn copy_budget_fallback_keeps_the_cropped_and_rotated_print_size() {
    use hayro_write::hayro_syntax::object::Name as PdfName;

    let editor_size = PageSize::new(612.0, 306.0);
    let mut correction = PageCorrection {
        rotation_quarter_turns: 1,
        ..PageCorrection::default()
    };
    correction.crop.top_right.x = 0.5;
    correction.crop.bottom_right.x = 0.5;
    let mut annotations = Annotations::default();
    annotations.set_tool(Tool::Rectangle);
    annotations.set_filled(true);
    annotations.begin(Pointer::Mouse, Point::new(306.0, 102.0), editor_size);
    assert!(annotations.finish(
        Pointer::Mouse,
        Point::new(408.0, 204.0),
        false
    ));
    let page = |document, image_height| {
        ExportPage::new(editor_size, None, &annotations).with_pdf(
            PdfPageSource {
                document: uuid::Uuid::from_u128(document),
                page_index: 0,
            },
            uncompressed_scan(image_height),
            correction,
        )
    };
    let pages = [page(1, 44), page(2, 24)];
    let attempt = iced::futures::executor::block_on(export_attempt(
        &pages,
        false,
        MAX_PDF_BYTES,
        4_096,
        &mut async |_, _, _| true,
    ))
    .unwrap();
    let ExportAttempt::Complete(bytes) = attempt else {
        panic!("expected a completed mixed export");
    };
    let pdf = open_pdf(bytes).unwrap();
    assert!(
        pdf.pages()
            .iter()
            .all(|page| page.render_dimensions() == (72.0, 36.0))
    );
    let source = PdfName::new_unescaped(b"Source");
    assert!(pdf.pages()[0].resources().get_x_object(&source).is_some());
    let flattened = pdf.pages()[1].resources();
    assert!(flattened.get_x_object(&source).is_none());
    let image = flattened
        .get_x_object(&PdfName::new_unescaped(b"Image"))
        .unwrap();
    assert_eq!(image.dict().get::<u32>(b"Width"), Some(300));
    assert_eq!(image.dict().get::<u32>(b"Height"), Some(150));
    let pixels =
        fastfill::pdf_import::raster_pdf_page(&pdf, 1, (72, 36)).unwrap();
    assert_eq!(pixels.get_pixel(42, 18).0, [0, 0, 0, 255]);
    assert_eq!(pixels.get_pixel(10, 10).0, [255; 4]);
}

#[test]
fn finished_pdf_trailer_counts_toward_the_size_limit() {
    let pages = [blank(PageSize::new(72.0, 72.0))];
    let run = |limit| {
        iced::futures::executor::block_on(export_with_limit(
            &pages,
            false,
            limit,
            &mut async |_, _, _| true,
        ))
    };
    let size = run(MAX_PDF_BYTES).unwrap().len();
    assert!(run(size).is_ok());
    assert_eq!(
        run(size - 1).unwrap_err(),
        "Exported PDF exceeds the 100 MiB limit.",
    );
}

#[test]
fn preserved_export_checks_cancellation_before_opening_each_source() {
    let size = PageSize::new(72.0, 144.0);
    let source = Arc::new(rotated_pdf_fixture(1.0));
    let first = || {
        blank(size).with_pdf(
            PdfPageSource {
                document: uuid::Uuid::from_u128(1),
                page_index: 0,
            },
            source.clone(),
            PageCorrection::default(),
        )
    };
    let unreadable = blank(size).with_pdf(
        PdfPageSource {
            document: uuid::Uuid::from_u128(2),
            page_index: 0,
        },
        Arc::new(Vec::new()),
        PageCorrection::default(),
    );
    let mut checkpoints = Vec::new();
    let result = iced::futures::executor::block_on(export_pdf(
        vec![first(), first(), unreadable],
        false,
        async |done, total, stage| {
            checkpoints.push((done, total, stage));
            done == 0
        },
    ));
    assert_eq!(result.unwrap_err(), "PDF export canceled.");
    assert_eq!(
        checkpoints,
        [
            (0, 2, PdfStage::Interpreting),
            (1, 2, PdfStage::Interpreting)
        ]
    );
}

#[test]
fn export_cancellation_discards_the_result_at_every_page_boundary() {
    for cancel_at in 0..=2 {
        let pages = (0..2).map(|_| blank(PageSize::new(72.0, 72.0))).collect();
        let result = iced::futures::executor::block_on(export_pdf(
            pages,
            true,
            async |done, _, _| done < cancel_at,
        ));
        assert!(result.unwrap_err().contains("canceled"));
    }
}

#[test]
fn export_waits_for_progress_and_honors_cancel_during_the_wait() {
    use std::cell::{Cell, RefCell};
    use std::future::{Future, poll_fn};
    use std::task::{Context, Poll, Waker};

    let checkpoints = [
        (0, 2, PdfStage::Rasterizing),
        (0, 2, PdfStage::Encoding),
        (1, 2, PdfStage::Ready),
        (1, 2, PdfStage::Rasterizing),
        (1, 2, PdfStage::Encoding),
        (2, 2, PdfStage::Ready),
    ];
    for cancel_at in 0..checkpoints.len() {
        let canceled = Cell::new(false);
        let observed = RefCell::new(Vec::new());
        let pages = (0..2).map(|_| blank(PageSize::new(72.0, 72.0))).collect();
        let future = export_pdf(pages, true, async |done, total, stage| {
            observed.borrow_mut().push((done, total, stage));
            let mut yielded = false;
            poll_fn(|context| {
                if std::mem::replace(&mut yielded, true) {
                    Poll::Ready(())
                } else {
                    context.waker().wake_by_ref();
                    Poll::Pending
                }
            })
            .await;
            !canceled.get()
        });
        let mut future = std::pin::pin!(future);
        let mut context = Context::from_waker(Waker::noop());
        loop {
            match future.as_mut().poll(&mut context) {
                Poll::Pending => {
                    let count = observed.borrow().len();
                    assert_eq!(*observed.borrow(), checkpoints[..count]);
                    canceled.set(count == cancel_at + 1);
                }
                Poll::Ready(result) => {
                    assert!(result.unwrap_err().contains("canceled"));
                    assert_eq!(
                        observed.borrow().last(),
                        Some(&checkpoints[cancel_at])
                    );
                    assert_eq!(observed.borrow().len(), cancel_at + 1);
                    break;
                }
            }
        }
    }
}

#[test]
fn export_filters_scan_rows_losslessly_in_gray_and_color() {
    for color in [false, true] {
        let source = image::RgbaImage::from_fn(300, 400, |x, y| {
            #[allow(clippy::cast_possible_truncation)]
            let value =
                (x.wrapping_mul(73) ^ (x / 7)).wrapping_add(y / 2) as u8;
            #[allow(clippy::cast_possible_truncation)]
            let pixel = if color {
                [
                    value,
                    value.wrapping_add((y % 11) as u8),
                    value.wrapping_add((x % 17) as u8),
                    255,
                ]
            } else {
                [value, value, value, 255]
            };
            image::Rgba(pixel)
        });
        let size = PageSize::new(72.0, 96.0);
        let mut annotations = Annotations::default();
        annotations.set_tool(Tool::Text);
        annotations.begin_text(Point::new(5.0, 5.0), size, 1.0);
        annotations.update_text("1234", PageSize::new(60.0, 30.0));
        annotations.accept_text();
        let page = ExportPage::new(
            size,
            Some(Handle::from_rgba(300, 400, source.into_raw())),
            &annotations,
        );
        let expected =
            rasterize(&mut software_renderer(), &page, (300, 400)).unwrap();
        let previous = unfiltered_pdf(&expected, size, (300, 400));
        let pdf = iced::futures::executor::block_on(export_pdf(
            vec![page],
            true,
            async |_, _, _| true,
        ))
        .unwrap();
        assert!(
            pdf.len() * 2 < previous.len(),
            "filtered={}, previous={}, color={color}",
            pdf.len(),
            previous.len(),
        );
        let pages = rasterized_pages(pdf);
        let error: u64 = pages[0]
            .as_raw()
            .iter()
            .zip(&expected)
            .map(|(a, b)| u64::from(a.abs_diff(*b)))
            .sum();
        assert!(error < expected.len() as u64, "channel error={error}");
    }
}

fn unfiltered_pdf(
    pixels: &[u8],
    size: PageSize,
    (w, h): (u32, u32),
) -> Vec<u8> {
    let samples: Vec<_> = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| p[..3].iter().copied())
        .collect();
    let mut png = Vec::new();
    PngEncoder::new_with_quality(
        &mut png,
        CompressionType::Default,
        FilterType::NoFilter,
    )
    .write_image(&samples, w, h, image::ExtendedColorType::Rgb8)
    .unwrap();
    let compressed = png_image_data(&png).unwrap();
    let mut pdf = Pdf::new();
    let (catalog, tree, page, stream, image) = (
        Ref::new(1),
        Ref::new(2),
        Ref::new(3),
        Ref::new(4),
        Ref::new(5),
    );
    pdf.catalog(catalog).pages(tree);
    pdf.pages(tree).kids([page]).count(1);
    write_page(&mut pdf, page, tree, stream, size, None, Some(image));
    write_image(
        &mut pdf,
        image,
        (w, h),
        (&compressed, false, Filter::FlateDecode),
        None,
    );
    pdf.finish()
}

#[test]
fn compact_export_uses_high_quality_jpeg_for_scans_and_png_for_line_art() {
    let mut pixels = image::load_from_memory(include_bytes!(
        "../../../tests/samples/datum-form.png"
    ))
    .unwrap()
    .resize_exact(600, 800, image::imageops::FilterType::Triangle)
    .into_rgba8();
    // Deterministic scanner noise: clean line art should prefer PNG instead.
    let mut noise = 1_u32;
    for pixel in pixels.pixels_mut() {
        noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let shade = (noise >> 28) as u8;
        for channel in &mut pixel.0[..3] {
            *channel = channel.saturating_sub(shade);
        }
    }
    let handle = Handle::from_rgba(600, 800, pixels.into_raw());
    let size = PageSize::new(144.0, 192.0);
    let mut annotations = Annotations::default();
    annotations.set_tool(Tool::Text);
    annotations.begin_text(Point::new(5.0, 5.0), size, 1.0);
    annotations.update_text("1234", PageSize::new(100.0, 30.0));
    annotations.accept_text();
    let page = || ExportPage::new(size, Some(handle.clone()), &annotations);
    let lossless = iced::futures::executor::block_on(export_pdf(
        vec![page()],
        true,
        async |_, _, _| true,
    ))
    .unwrap();
    let compact = iced::futures::executor::block_on(export_pdf(
        vec![page()],
        false,
        async |_, _, _| true,
    ))
    .unwrap();
    assert!(compact.windows(10).any(|s| s == b"/DCTDecode"));
    assert!(
        compact.len() < lossless.len(),
        "compact={}, lossless={}",
        compact.len(),
        lossless.len()
    );
    let expected = rasterized_pages(lossless);
    let actual = rasterized_pages(compact);
    assert_eq!(expected[0].dimensions(), actual[0].dimensions());
    let mut error = 0_u64;
    let mut black = 0;
    let mut retained = 0;
    for (expected, actual) in expected[0].pixels().zip(actual[0].pixels()) {
        for (a, b) in expected.0.iter().zip(actual.0) {
            error += u64::from(a.abs_diff(b));
        }
        if expected.0[..3].iter().all(|v| *v < 32) {
            black += 1;
            retained += usize::from(actual.0[..3].iter().all(|v| *v < 64));
        }
    }
    assert!(
        error < expected[0].as_raw().len() as u64 * 2,
        "average channel error must stay below 2: {error}"
    );
    assert!(
        black > 500 && retained * 100 >= black * 99,
        "small black text must remain legible: {retained}/{black}"
    );
    let (_, gray, filter) =
        image_stream(vec![255; 64 * 64 * 4], (64, 64), false).unwrap();
    assert!(gray && matches!(filter, Filter::FlateDecode));
}

#[test]
#[ignore = "Explicit real-document import/export size and timing probe"]
fn real_document_export_size_and_timing() {
    let path = std::env::var_os("FASTFILL_PDF_INPUT").expect("PDF input path");
    let original = std::fs::read(path).unwrap();
    if std::env::var_os("FASTFILL_PDF_PRESERVED_ONLY").is_some() {
        probe_preserved_export(&Arc::new(original));
        return;
    }
    let started = std::time::Instant::now();
    let source = Arc::new(original);
    let previews = iced::futures::executor::block_on(
        fastfill::pdf_import::inspect_previews(
            source.clone(),
            100,
            async |_, _, _| true,
        ),
    )
    .unwrap();
    let imported = started.elapsed();
    let document = uuid::Uuid::new_v4();
    let pages: Vec<_> = previews
        .into_iter()
        .enumerate()
        .map(|(page_index, page)| {
            let (width, height) = page.dimensions;
            #[allow(clippy::cast_precision_loss)]
            let size =
                PageSize::new(612.0, 612.0 * height as f32 / width as f32);
            blank(size).with_pdf(
                PdfPageSource {
                    document,
                    page_index,
                },
                source.clone(),
                PageCorrection::default(),
            )
        })
        .collect();
    let compact_pages = pages
        .iter()
        .map(|page| ExportPage {
            size: page.size,
            image: page.image.clone(),
            annotations: page.annotations.clone(),
            source_pdf: page.source_pdf.clone(),
        })
        .collect();
    let started = std::time::Instant::now();
    let lossless = iced::futures::executor::block_on(export_pdf(
        pages,
        true,
        async |_, _, _| true,
    ))
    .unwrap();
    let encoded = started.elapsed();
    let started = std::time::Instant::now();
    let pdf = iced::futures::executor::block_on(export_pdf(
        compact_pages,
        false,
        async |_, _, _| true,
    ))
    .unwrap();
    eprintln!(
        "original={} lossless={} compact={} import={imported:?} \
         lossless_time={encoded:?} compact_time={:?}",
        source.len(),
        lossless.len(),
        pdf.len(),
        started.elapsed(),
    );
    if let Some(path) = std::env::var_os("FASTFILL_PDF_OUTPUT") {
        use std::io::Write as _;
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .unwrap()
            .write_all(&pdf)
            .unwrap();
    }
}

fn probe_preserved_export(source: &Arc<Vec<u8>>) {
    use hayro_write::hayro_syntax::object::Name;
    let original = fastfill::pdf_import::open_pdf(source.clone()).unwrap();
    let document = uuid::Uuid::new_v4();
    let pages = original
        .pages()
        .iter()
        .enumerate()
        .map(|(page_index, page)| {
            let (width, height) = page.render_dimensions();
            blank(PageSize::new(612.0, 612.0 * height / width)).with_pdf(
                PdfPageSource {
                    document,
                    page_index,
                },
                source.clone(),
                PageCorrection::default(),
            )
        })
        .collect();
    let output = iced::futures::executor::block_on(export_pdf(
        pages,
        false,
        async |_, _, _| true,
    ))
    .unwrap();
    let size = output.len();
    let result = fastfill::pdf_import::open_pdf(output).unwrap();
    assert_eq!(original.pages().len(), result.pages().len());
    assert!(result.pages().iter().all(|page| {
        page.resources()
            .get_x_object(&Name::new_unescaped(b"Source"))
            .is_some()
    }));
    eprintln!("original={} preserved={size}", source.len());
}

#[test]
fn export_uses_committed_layers_and_excludes_selection_and_drafts() {
    let size = PageSize::new(144.0, 144.0);
    let mut annotations = Annotations::default();
    annotations.set_tool(Tool::Rectangle);
    annotations.set_color(AnnotationColor::Blue);
    annotations.set_filled(true);
    annotations.begin(Pointer::Mouse, Point::new(10.0, 10.0), size);
    annotations.finish(Pointer::Mouse, Point::new(100.0, 100.0), false);
    let committed = ExportPage::new(size, None, &annotations);
    // Selected object's handles and an unfinished draft must not leak out.
    annotations.begin(Pointer::Mouse, Point::new(105.0, 105.0), size);
    annotations.drag(Pointer::Mouse, Point::new(140.0, 140.0), false);
    let draft = ExportPage::new(size, None, &annotations);
    let mut renderer = software_renderer();
    let before = rasterize(&mut renderer, &committed, (600, 600)).unwrap();
    let after = rasterize(&mut renderer, &draft, (600, 600)).unwrap();
    assert_eq!(before, after);
    let pixel = |x: usize, y: usize| &before[(y * 600 + x) * 4..][..4];
    assert_eq!(pixel(200, 200), [0, 102, 204, 255]);
    assert_eq!(pixel(500, 500), [255; 4]);
}

#[test]
fn page_clipping_preserves_visible_parts_of_edge_strokes() {
    use fastfill::annotations::{
        AnnotationGeometry, LineKind, ShapeAnnotation,
    };
    let mut page = blank(PageSize::new(144.0, 144.0));
    for (start, end) in [
        (Point::new(10.0, 2.0), Point::new(130.0, 2.0)),
        (Point::new(-2.0, 20.0), Point::new(-2.0, 100.0)),
        (Point::new(-10.0, 120.0), Point::new(30.0, 120.0)),
    ] {
        page.annotations
            .push(OwnedAnnotation::Shape(ShapeAnnotation {
                id: uuid::Uuid::new_v4(),
                geometry: AnnotationGeometry::Linear {
                    kind: LineKind::Line,
                    start,
                    end,
                },
                stroke_width: 10.0,
                color: AnnotationColor::Black,
                filled: false,
                rotation: 0.0,
            }));
    }
    let pixels =
        rasterize(&mut software_renderer(), &page, (600, 600)).unwrap();
    let pixel = |x: usize, y: usize| &pixels[(y * 600 + x) * 4..][..4];
    for (x, y) in [(200, 1), (200, 20), (1, 200), (0, 500), (100, 500)] {
        assert_eq!(pixel(x, y), [0, 0, 0, 255], "at {x},{y}");
    }
    for (x, y) in [(200, 40), (20, 200), (140, 500)] {
        assert_eq!(pixel(x, y), [255; 4], "at {x},{y}");
    }
}

#[test]
fn flattened_formatted_text_remains_visible_and_obeys_layer_order() {
    let size = PageSize::new(144.0, 144.0);
    let mut annotations = Annotations::default();
    let text = "Bold italic\nunderlined";
    annotations.set_tool(Tool::Text);
    annotations.begin_text(Point::new(10.0, 10.0), size, 1.0);
    let format = TextFormat {
        bold: true,
        italic: true,
        underline: true,
        color: AnnotationColor::Red,
        ..TextFormat::default()
    };
    annotations.set_text_format(format);
    annotations.update_text(text, PageSize::new(180.0, 80.0));
    annotations.accept_text();
    let text_only = ExportPage::new(size, None, &annotations);
    annotations.set_tool(Tool::Rectangle);
    annotations.set_color(AnnotationColor::Yellow);
    annotations.set_filled(true);
    annotations.begin(Pointer::Mouse, Point::new(50.0, 10.0), size);
    annotations.finish(Pointer::Mouse, Point::new(140.0, 130.0), false);
    let covered = ExportPage::new(size, None, &annotations);
    let mut renderer = software_renderer();
    let pixels = rasterize(&mut renderer, &text_only, (600, 600)).unwrap();
    assert!(
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] > 150 && p[1] < 100)
            .count()
            > 500,
        "formatted red text must remain visible"
    );
    let pixels = rasterize(&mut renderer, &covered, (600, 600)).unwrap();
    let preview = canvas_reference(&mut renderer, size, &annotations);
    let difference: u64 = pixels
        .iter()
        .zip(preview)
        .map(|(a, b)| u64::from(a.abs_diff(b)))
        .sum();
    assert!(
        difference < u64::try_from(pixels.len()).unwrap(),
        "export must match the actual page canvas: {difference}"
    );
    for y in 50..520 {
        for x in 215..570 {
            assert_eq!(
                &pixels[(y * 600 + x) * 4..][..4],
                [245, 196, 0, 255],
                "shape must cover the older text"
            );
        }
    }
}

#[test]
fn lossless_pdf_round_trip_preserves_rotated_text_alpha_and_edge_clipping() {
    use fastfill::annotations::{
        AnnotationGeometry, InkKind, ShapeAnnotation, ShapeKind, TextAnnotation,
    };
    use fastfill::geometry::Rect;

    let mut page = blank(PageSize::new(144.0, 144.0));
    page.annotations = vec![
        OwnedAnnotation::Shape(ShapeAnnotation {
            id: uuid::Uuid::new_v4(),
            geometry: AnnotationGeometry::Bounded {
                kind: ShapeKind::Oval,
                bounds: Rect::new(-20.0, 10.0, 130.0, 100.0),
            },
            stroke_width: 6.0,
            color: AnnotationColor::Argb(0x8000_66cc),
            filled: true,
            rotation: 0.3,
        }),
        OwnedAnnotation::Text(TextAnnotation {
            id: uuid::Uuid::new_v4(),
            text: "Rotated\nÁrvíztűrő".into(),
            bounds: Rect::new(25.0, 35.0, 110.0, 55.0),
            format: TextFormat {
                font_size: 18.0,
                bold: true,
                italic: true,
                underline: true,
                color: AnnotationColor::Red,
                ..TextFormat::default()
            },
            rotation: 0.4,
        }),
        OwnedAnnotation::Shape(ShapeAnnotation {
            id: uuid::Uuid::new_v4(),
            geometry: AnnotationGeometry::Ink {
                kind: InkKind::Highlighter,
                points: vec![Point::new(5.0, 60.0), Point::new(140.0, 60.0)],
            },
            stroke_width: 12.0,
            color: AnnotationColor::Yellow,
            filled: false,
            rotation: 0.0,
        }),
    ];
    let expected =
        rasterize(&mut software_renderer(), &page, (600, 600)).unwrap();
    let pdf = iced::futures::executor::block_on(export_pdf(
        vec![page],
        true,
        async |_, _, _| true,
    ))
    .unwrap();
    if let Some(path) = std::env::var_os("FASTFILL_PDF_EXPORT_SAMPLE") {
        std::fs::write(path, &pdf).unwrap();
    }
    let pages = rasterized_pages(pdf);
    let actual = pages[0].as_raw();
    assert_eq!(expected.len(), actual.len());
    let total_error: u64 = expected
        .iter()
        .zip(actual)
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum();
    assert!(
        total_error < u64::try_from(expected.len()).unwrap(),
        "round-trip average channel error must stay below 1: {total_error}"
    );
    assert_eq!(pages[0].get_pixel(599, 599).0, [255; 4]);
}

fn software_renderer() -> iced::Renderer {
    iced::futures::executor::block_on(new_renderer()).unwrap()
}

fn canvas_reference(
    renderer: &mut Renderer,
    size: PageSize,
    annotations: &Annotations,
) -> Vec<u8> {
    use super::super::{CanvasLayer, CanvasState, PageCanvas};
    use fastfill::annotations::DragModifiers;
    use fastfill::geometry::Navigation;
    use iced::widget::canvas::Program;

    // 144-point page plus the UI's 36-point margin on each side. Rendering
    // the real canvas at the same DPI catches shaping/placement divergence.
    let bounds =
        Rectangle::new(iced::Point::ORIGIN, iced::Size::new(216.0, 216.0));
    renderer.reset(bounds);
    let canvas = PageCanvas {
        image: None,
        navigation: Navigation::default(),
        page_size: size,
        annotations,
        input_epoch: 0,
        input_enabled: false,
        modifiers: DragModifiers::default(),
        layer: CanvasLayer::Background,
    };
    for layer in std::iter::once(CanvasLayer::Background).chain(
        annotations
            .ordered_annotations()
            .map(CanvasLayer::Annotation),
    ) {
        renderer.with_layer(bounds, |renderer| {
            for geometry in (PageCanvas { layer, ..canvas }).draw(
                &CanvasState::default(),
                renderer,
                &iced::Theme::Light,
                bounds,
                iced::mouse::Cursor::Unavailable,
            ) {
                renderer.draw_geometry(geometry);
            }
        });
    }
    let pixels = renderer.screenshot(
        iced::Size::new(900, 900),
        300.0 / 72.0,
        Color::WHITE,
    );
    let image = image::RgbaImage::from_raw(900, 900, pixels).unwrap();
    image::imageops::crop_imm(&image, 150, 150, 600, 600)
        .to_image()
        .into_raw()
}

fn rasterized_pages(bytes: Vec<u8>) -> Vec<image::RgbaImage> {
    let source = fastfill::pdf_import::open_pdf(bytes).unwrap();
    (0..source.pages().len())
        .map(|index| {
            fastfill::pdf_import::raster_pdf_page_for_export(
                &source,
                index,
                PageCorrection::default(),
            )
            .unwrap()
        })
        .collect()
}
