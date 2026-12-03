# FastFill project plan

FastFill is the sole application in this repository. Promotion was authorized on
2026-11-03; remaining Mac/SP6 checks stay explicit and do not postpone the
repository transition. Earlier implementation history remains in Git.

## Accepted implementation

- [x] Image/PDF import, adaptive PDF DPI, image orientation and page reordering.
- [x] Shapes, text, ink, layered/mixed selection, transforms and bounded
  history.
- [x] Font controls, keyboard formatting, snapping and image-anchored
  correction.
- [x] Legacy project loading, atomic saving, PDF export and native recovery.
- [x] Native Windows/Linux camera preview, framing, capture and orientation.
- [x] Browser camera preview, review, framing, automatic capture and downloads.
- [x] Desktop/touch UI polish, animated rail, command palette and shortcuts.
- [x] Browser text/clipboard/font fixes and resize acceptance manually
  confirmed.
- [x] Linux portable app, Windows download/run, legacy project open and SP6
  front/rear camera selection, resolution, framing and mirroring confirmed.
- [x] SP6 sidebar touch taps, annotation gestures and native icon/signature
  fixes.
- [x] SP6 project save, reopen and PDF export.
- [x] Browser archives tested at site root and subpaths, desktop and mobile.

## Primary project transition

- [x] Move application sources, tests, assets, examples and docs to the root.
- [x] Remove the retired application and its framework/build/release files.
- [x] Keep shared image/PDF fixtures, goldens and the sample-form generator.
- [x] Use FastFill naming for the crate, binaries, bundles, archives and UI.
- [x] Make the root README standalone, including Windows certificate trust.
- [x] Use one workflow and publication gate for all four platform archives.
- [x] Publish development builds from master and releases from version tags.
- [x] Deploy GitHub Pages only after successful tagged publication.
- [x] Run the full native suite, strict native/browser Clippy, formatting,
  browser-adapter/release/cache tests and workflow dependency checks.
- [x] Build from the root and verify extracted Linux and browser archives.
- [x] Confirm the renamed development release, `v1.0.0-alpha.1` release and
  tagged Pages deployment. User confirms success after allowing `v*` tags in the
  `github-pages` environment on 2026-11-03.

## Browser PDF feedback — 2026-11-05

- [x] Improve flattened PDF compression losslessly, with grayscale/color and
  rendering regressions plus an opt-in real-document size probe.
- [x] Await browser repainting between PDF import/export stages and recheck
  cancellation after waiting. Include export rendering/compression progress,
  async-boundary regressions and a hidden-tab timer fallback.
- [x] Manually check visible browser import/export progress. User confirms
  progress is properly reported. The Chrome lockup was not reproduced.
- [x] Manually check browser import/export cancellation between stages. User
  confirms both operations cancel correctly.
- [x] Default to compact JPEG at quality 95, retaining lossless compression when
  smaller. Keep an explicit lossless export command. User accepts this policy.
  `test-3.pdf` embeds nine 4961×7013 JPEG scans: input 16,750,592 bytes,
  previous export 26,023,525 bytes, improved lossless export 19,251,808 bytes.
  User confirms compact export is now 11.2 MB.

## PDF page preservation

- [x] Store original PDFs once per import and retain their references on save.
- [x] Export supported uncorrected PDF pages with their original content and
  physical dimensions. Draw FastFill annotations above them. Unannotated
  `test-3.pdf` exports at 16,752,901 bytes versus 16,750,592 bytes in the
  source, keeping all nine scan images. The user confirmed preserved content and
  visible annotations in an exported PDF.
- [x] Generate PDF canvas previews on demand, retain only the active raster and
  small rail thumbnails, and save PDF-backed pages without preview PNGs. Raise
  the project cap to 100 pages with the 20-image-page and raster budgets still
  in place for image-backed pages. A native probe of `test-3.pdf` used about
  12.5 MB for the nine thumbnails and the active page's pixel buffers. The user
  accepted the preview slice.
- [x] Preserve PDF content through axis-aligned crops and quarter-turn
  rotations. Verify physical dimensions and annotation alignment for all four
  orientations.
- [x] Keep PDF crops rectangular during manual corner drags from a rectangular
  frame. Draw rotated frame previews from pre-rotated pixels, and rotate PDF
  annotations with the page. Preserve stroke width relative to the PDF content
  through crop and rotation. User accepted the crop, annotation rotation and
  stroke-width behavior.
- [x] Check preview switching, save/reopen and flattened fallback from a larger,
  mixed project in WASM.
- [ ] Check the same mixed-project workflow in desktop builds.
- [x] In WASM, open `artifacts/reviews/27-page-pdf.docscan` and scroll the page
  rail until the first annotated thumbnail leaves and re-enters view. Check that
  the other thumbnails and page numbers stay visible with multisampling enabled.
  Check curved annotation edges on the canvas and marks in thumbnails.
- [x] User confirmed that a cropped and rotated PDF exports with selectable
  text, correct physical page dimensions and aligned annotations.

## Phone layout

- [x] Check the WASM phone layout on a physical device. Open a 27-page project,
  scroll and select pages, reorder, change tools, format text, pinch and pan.
  Rotate the device with a sheet open and check that all controls remain
  reachable. Retest the wider browser layout with the same project.
- [x] Check centered project and menu labels on a phone. In Firefox Responsive
  Design Mode at 360×760 and DPR 4, verify canvas size and touch hit positions.
- [x] Confirm that the rail scrollbar appears during use and fades when idle.
- [x] Check the native keyboard for text annotations and the compact Style sheet
  on a physical phone and in browser device emulation.
- [x] Verify that Rename project opens the keyboard on a physical phone.

## Remaining hardware validation

- [ ] SP6 touch and Surface Pen at 150% and 200% display scaling.
- [ ] Physical system sleep/resume and camera-permission denial calibration. An
  open preview must stay paused until Resume and require fresh frames.
- [ ] A 20-page project and repeated scans: memory, latency and thermal
  behavior.
- [ ] Real Mac: Gatekeeper approval, launch, file dialogs, open/save/export and
  display scaling. Ad-hoc signing is not Developer ID/notarization.
- [ ] Physical Mac Cmd-key checks; browser-host and automated mappings passed.
- [ ] Visual edge-sliver stroke thinning and thick small Check/Cross marks.

The native camera path already passed laptop and SP6 front/rear checks. Native
macOS camera support remains deferred at the user's request. Browser capture is
separate and already accepted. Timed browser profiling remains deferred unless
visible lag returns.

## Known limits and future work

- Browser image/PDF processing runs on the UI thread; large jobs can pause it.
- Browser recovery and a close-tab unsaved-project guard are not implemented.
- Browser clipboard requires HTTPS/localhost and browser permission.
- Dense ink can be rejected at release; damaged PDF content arrays can lose
  undecodable streams. Both limitations were explicitly accepted.
- Sharp, contrasted backgrounds can mislead automatic framing. Keep manual
  review and adjustment; preserve existing real-device detector calibration.
- Legacy soft-wrap hints load, but text uses explicit newlines and natural
  width. Unmapped font families and affine scaling/shear are rejected
  explicitly.
- Flattened PDF pages use the current 612-point-width convention. Preserved PDF
  pages keep their original physical scale through crop and rotation. Cropped
  content can remain in preserved PDFs.
- Canvas editing requires a pointing device; screen-reader support is limited.

Do not close hardware checkpoints based only on software tests. Record manual
results here as they arrive. See [development](DEVELOPMENT.md) and the
[manual](MANUAL.md) for reproducible workflows and diagnostics.
