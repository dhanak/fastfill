# FastFill user manual

FastFill turns scanned images, PDFs, and camera photos into annotated pages.
Save an editable `.docscan` project; export a PDF when the document is ready to
share. This guide covers the desktop app and browser build. Camera capture is
available in supported Windows and Linux desktop builds and the browser.

## Start and organize a project

The desktop window opens maximized; restore or resize it as needed.

Open the project-name menu at top left for **New project** or **Open project**.
On desktop, you can also launch FastFill with a `.docscan` file path to open it
directly. Quote paths containing spaces when using a shell. Use **Add image** or
**Import PDF** in the Pages rail to add pages. **Replace image** changes the
selected page's source; FastFill asks before replacing a page with annotations.
Thumbnails show committed annotations. Click one to switch pages. Drag a
thumbnail to reorder; drop outside the rail or press Escape to cancel. The page
menu also moves the current page one place earlier or later. **Delete page**
asks for confirmation.

When pages overflow the rail, a gutter appears on the right. Drag in the gutter
to scroll by touch. The scrollbar brightens while scrolling or hovering at the
edge, then fades to a visible idle thumb.

![Main window with the Text tool active beside a sample form](screenshots/workspace.png)

The header holds Undo, Redo, zoom, Save, Export PDF, Commands, and Shortcuts.
**Fit** shows the whole page; **1:1** returns to actual size. On narrow windows,
less-used actions move into **More**. Scroll over the canvas to zoom at the
pointer; right-drag to pan. The Navigate tool pans by mouse drag or one finger;
two fingers pan and pinch to zoom.

## Work on a phone

In a phone-sized browser window, tap **Pages** in the header to browse numbered
thumbnails. Tap a thumbnail to open that page. **Add** opens image, PDF and
camera import. **Manage** has edit, replace, delete and page order controls.

The bottom dock gives you **Pan**, **Select**, **Text** and **Draw**. Draw
recalls your last drawing tool. Tap **Tools** for the complete picker or
**Style** to change properties and act on selected annotations. Swipe vertically
to scroll a sheet. Use **Close** or tap outside to return to the canvas. Pinch
and pan on the document. The header menu has undo, redo, fit and PDF export.
**Commands** shows a grouped tap list. Use **−** and **+** in **Style** to
change text size and stroke width. Lift your drawing finger before opening the
project menu. With a keyboard, Escape closes **Style** and discards a pending
size or width. Undo and Redo discard a pending number and keep **Style** open.
Annotation shortcuts and canvas text editing pause while a sheet is open.

With **Text** active, tap the page to open the phone keyboard and a text field.
Use the keyboard's return key for line breaks, **Done** to keep the edit, or
**Cancel** to discard it. Closing **Style** returns focus to the text field. If
the keyboard stays closed, tap the field to reopen it. The browser limits text
to 10,000 UTF-16 code units and may shorten oversized pastes. If an edit exceeds
the project storage budget, FastFill shows the reason beside the field and
restores the previous text.

## Draw and edit annotations

Choose a tool in the Tools panel: Select, Rectangle, Oval, Line, Arrow, Check,
Cross, Text, Pen, or Highlight. Draw with a drag; click with Text to place its
caret and type. Set color and line width (0.25–40 px) in the panel. Closed
shapes can be filled. Text has font, size, bold, italic, and underline controls.
Changing a property with an annotation selected edits that annotation; without a
selection it sets the next annotation's default. Switching tools clears
selection.

While editing text or with text annotations selected, **Ctrl+B**, **Ctrl+I** and
**Ctrl+U** toggle bold, italic and underline (use Cmd on macOS).

With **Select**, click an annotation to select it. Drag a selected annotation or
its visible handles to move or resize it; use the rotation knob where available.
Drag from empty space or an unselected object for a marquee. **Ctrl+click** adds
or removes one object; **Ctrl+drag** forces a new marquee even over a selection.
**Ctrl+A** selects every annotation on the page (Cmd+A on macOS). Escape clears
selection. The panel's To back/To front buttons change layer order; Delete
removes the selection, while Delete all removes every annotation on the current
page. Undo and Redo apply to the active page.

Hold **Ctrl** while drawing or resizing for a square/circle or a 45° line/arrow.
Ctrl+drag on the rotation knob snaps to 45°; **To 0°** resets rotation. Hold
Shift to force move or Alt to force resize when the relevant handles are shown.
Turn on **Smart snap** for form boxes and text lines; it can place marks in
boxes and start or reuse text at a detected line. Detection may also find
decorative lines, so inspect the result before saving.

For text, **Enter** accepts the edit; **Shift+Enter** inserts a line break. Text
does not wrap automatically. Clicking away accepts; **Escape** discards the
pending text and formatting changes. A selected text box is still an ordinary
movable annotation until you enter text editing with the Text tool.

## Crop, rotate, and correct pages

Select a page and choose **Edit page** in the rail or **Pages → Manage** on a
phone. **Frame** shows the source and draggable crop corners. **Auto frame**
proposes a document outline; **Full frame** resets it. Ctrl+drag a corner to
snap it to nearby image edges or corners. Rotate left/right as needed. Choosing
a color mode, brightness, or contrast automatically shows **Preview**, where you
can inspect the result at Fit or 1:1. Hold **Compare** to see the original;
release it to return to the adjusted preview. You can switch Frame and Preview
without losing pending changes. **Accept** applies them; **Cancel** or Escape
keeps the old page.

![Page editor showing framing controls and the sample form](screenshots/page-edit.png)

Annotations stay tied to the image when it is cropped, rotated, or scaled.
FastFill warns if an edit would displace annotations. Inspect those placements
after Accept; Undo can restore the prior page state.

On an imported PDF, drag a corner in **Frame** for a rectangular crop. If an
earlier perspective crop is active, choose **Full frame** first. PDF annotations
turn with the page when you use **Rotate left** or **Rotate right**. Cropping or
rotating a PDF keeps strokes proportional to the source page within the
supported width range.

## Capture from a camera

Choose **Camera** in the rail. On Windows/Linux desktop and in the browser, the
live view uses a floating control dock: Cancel, Rotate, Mirror, Capture,
Pause/Resume, and Settings. A separate corner button switches cameras. Settings
lets you choose the camera or refresh the device list. Native builds also let
you choose the resolution; the browser picks it automatically. Front-facing
cameras are mirrored in the preview by default to help aim the paper; the image
is unmirrored when you choose **Use photo**.

![Camera controls around an illustrative preview frame](screenshots/camera.png)

The blue area is a synthetic test frame; a live camera image appears there in
normal use.

Hold the document steady for automatic capture, or press the circular Capture
button yourself. A progress ring and message appear over the image. After
capture, review the photo: **Retake** restarts the preview; **Use photo** sends
it to the page editor for framing and correction. Cancel there cancels the
correction, not the already accepted photo. If preview pauses after sleep or a
camera interruption, use Resume preview; the steadiness countdown starts over.

In the browser, allow camera access when prompted. Automatic capture uses the
same one-second steadiness check, shows the detected frame on the review photo,
and suggests it in the page editor. Manual Capture remains available at any
time; use **Auto frame** in the page editor if that photo needs a framing
suggestion. The browser needs HTTPS or localhost for camera access.

## Save, export, and recover

**Save** writes an editable `.docscan` project on desktop. Use **Save as** in
the project-name menu to choose a different file. In the browser, choose
**Rename project** from that menu to set the name used for future `.docscan` and
PDF downloads. On a phone, **Rename project** opens the keyboard for the name
field. **Save** downloads a project copy. **Export PDF** creates a document for
sharing, but it is not a substitute for the editable project. Save before
closing or starting another project. Desktop builds keep an unsaved recovery
snapshot and offer to restore it after an interrupted session; still save
explicitly. The browser build does not provide that native recovery feature.

**Export PDF** preserves supported imported PDF page content, including original
text, vectors and compressed scans. Rectangular crops and 90° rotations keep the
original physical scale. FastFill annotations appear on top as a transparent
overlay sized to the exported page. Overlays render at up to 300 DPI within the
per-image raster limit. Perspective corrections, color adjustments and some PDFs
with existing interactive or document-level features use flattened export.
FastFill flattens a source at its physical page size if copying it would exceed
the 100 MiB export limit. If an export with copied content still exceeds the
limit, FastFill retries once with less space for copies. The finished PDF must
fit the limit.

Flattened pages render at up to 300 DPI, reduced as needed to fit per-image and
batch raster limits. They use high-quality JPEG (quality 95) or lossless
compression when smaller. Choose **Export lossless PDF** from the main menu or
Commands to flatten the entire document with lossless compression.

The editable project stores the complete original PDF for as long as any of its
pages are used. A project can therefore contain source pages you removed from
the page list. Export follows the page list. FastFill warns before exporting a
rectangular crop that may retain content outside the visible area. Use **Export
lossless PDF** to share only the visible page pixels.

Projects hold up to 100 pages, including at most 20 image or blank pages. An
image may be at most 50 megapixels, with a 200-megapixel budget across source
images and a separate 200-megapixel budget for corrected images. If an operation
would exceed a limit, FastFill refuses it without changing the project. Each
page limits annotations. The document shares one undo/redo budget across pages.
When full, it drops distant steps on inactive pages first.

Memory and storage budgets reserve room for retained undo/redo states. Project
metadata is limited to 5 MiB. Images, original PDFs and metadata share a 600 MiB
storage budget.

FastFill renders the selected PDF page on demand and keeps small thumbnails for
the page rail. The preview resolution does not affect preserved PDF output.
Browser PDF import and export report progress and check for cancellation between
stages. The export banner shows which original PDF is being copied. Export
yields between original PDFs. A complex individual stage can still take time.
Errors and warnings can be dismissed manually and disappear after ten seconds.
Imported photos honor their stored orientation automatically.

## Find commands and shortcuts

Open **Commands** (magnifying glass) or press **Ctrl+.** (Cmd+. on macOS).
Search, use arrow keys to choose a result, then Enter; Escape closes it. Press
**F1** or the **Shortcuts** button for the full mouse, touch, keyboard, and
platform-specific modifier reference. The app version appears below the title.
F1 also works while Commands is open. The browser or operating system may
intercept F1; use the button in that case. In the browser build, **F11** toggles
browser full screen.

Resizing accepts active text. Browser text editing supports Ctrl/Cmd+A, C, X and
V; clipboard access needs HTTPS or localhost and browser permission. New project
is available from the project menu or Commands; the browser owns Ctrl/Cmd+N.
