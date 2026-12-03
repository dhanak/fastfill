//! Rail controls, thumbnail cards and the non-interactive floating layer.

use super::WIDTH;
use super::layout::{number_position, page_size, paper_bounds};
use super::{FastFill, ImagePicker, Message, Rail};
use crate::app::pages::EditorPage;
use crate::appearance::{self, accent};
use crate::icons::Glyph;
use crate::page_canvas::draw_annotation_with_stroke_floor;
use fastfill::geometry::{Rect as PageRect, fit_contain};
use iced::widget::{Row, Space, canvas, column, container, row, text};
use iced::{Color, Element, Fill, Point, Rectangle, Renderer, Size, Theme};
use iced::{Vector, mouse};

pub(in crate::app) fn view(state: &FastFill) -> Element<'_, Message> {
    let enabled = state.image_picker == ImagePicker::Idle
        && state.project.is_idle()
        && !state.confirm_delete_all
        && !state.confirm_delete_page
        && state.dragged_page.is_none();
    let menu = page_menu(state, enabled);
    let first = Row::new()
        .push(super::super::toolbar::icon_button(
            Glyph::AddImage,
            "Add image page",
            false,
            (enabled && state.pages.can_add()).then_some(Message::AddPage),
        ))
        .push(super::super::toolbar::icon_button(
            Glyph::ImportPdf,
            "Import PDF",
            false,
            (enabled && state.pages.pdf_capacity() > 0)
                .then_some(Message::ImportPdf),
        ));
    #[cfg(all(
        feature = "native-camera",
        any(target_os = "linux", target_os = "windows")
    ))]
    let first = first.push(super::super::toolbar::icon_button(
        Glyph::Camera,
        "Camera",
        false,
        crate::app::camera::can_open(state)
            .then_some(Message::Camera(crate::app::camera::Event::Begin)),
    ));
    #[cfg(target_arch = "wasm32")]
    let first = first.push(super::super::toolbar::icon_button(
        Glyph::Camera,
        "Camera",
        false,
        crate::app::web_camera::can_open(state).then_some(
            Message::BrowserCamera(crate::app::web_camera::Event::Begin),
        ),
    ));
    let first = first.spacing(8);
    let second = row![
        super::super::toolbar::icon_button(
            Glyph::ReplaceImage,
            "Replace image",
            false,
            enabled.then_some(Message::AskReplacePage),
        ),
        super::super::toolbar::icon_button(
            Glyph::EditPage,
            "Edit page",
            false,
            (enabled && state.image().is_some()).then_some(Message::PageEdit(
                crate::app::page_edit::Event::Begin,
            )),
        ),
        super::super::toolbar::icon_button(
            Glyph::Delete,
            "Delete page",
            false,
            enabled.then_some(Message::AskDeletePage),
        ),
    ]
    .spacing(8);
    let controls = column![
        row![
            text(format!("Pages ({})", state.pages.len()))
                .size(18)
                .width(Fill),
            menu,
        ]
        // Empty and active menus must occupy the same row during a drag.
        .height(appearance::CONTROL_HEIGHT)
        .align_y(iced::Alignment::Center),
        first,
        second,
    ]
    .spacing(8);
    container(
        controls
            .push(
                // Give the canvas an explicit layer/clip, like the document.
                iced::widget::stack![
                    iced::widget::Space::new().width(Fill).height(Fill),
                    canvas(Rail { app: state }).width(Fill).height(Fill),
                    canvas(AnnotationsLayer { app: state })
                        .width(Fill)
                        .height(Fill),
                ]
                .width(Fill)
                .height(Fill)
                .clip(true),
            )
            .spacing(6),
    )
    .width(WIDTH)
    .height(Fill)
    .padding(8)
    .style(container::bordered_box)
    .into()
}

fn page_menu(state: &FastFill, enabled: bool) -> Element<'static, Message> {
    if state.pages.len() < 2 {
        Space::new().width(48).height(40).into()
    } else {
        super::super::toolbar::icon_button(
            Glyph::More,
            "Page actions",
            state.open_menu == Some(super::super::menu::Kind::Page),
            enabled
                .then_some(Message::ToggleMenu(super::super::menu::Kind::Page)),
        )
    }
}

pub(super) fn draw(
    rail: &Rail<'_>,
    renderer: &Renderer,
    theme: &Theme,
    bounds: Rectangle,
    scrollbar_opacity: f32,
) -> Vec<canvas::Geometry> {
    let mut frame = canvas::Frame::new(renderer, bounds.size());
    let layout = rail.layout(bounds);
    let motion = rail.app.rail_motion.borrow();
    let local = |card: Rectangle| Rectangle {
        x: card.x - bounds.x,
        y: card.y - bounds.y,
        ..card
    };
    if let Some(drag) = rail.app.dragged_page.filter(|drag| drag.moving) {
        let gap = local(rail.card_bounds(drag.source, bounds));
        let outline = canvas::Path::rounded_rectangle(
            gap.position(),
            gap.size(),
            6.0.into(),
        );
        frame.fill(&outline, accent().scale_alpha(0.12));
        frame.stroke(
            &outline,
            canvas::Stroke::default()
                .with_color(accent())
                .with_width(2.0),
        );
        frame.fill_text(canvas::Text {
            content: "Drop here".into(),
            position: gap.center(),
            align_x: iced::widget::text::Alignment::Center,
            align_y: iced::alignment::Vertical::Center,
            size: 12.0.into(),
            color: theme.palette().text,
            shaping: iced::widget::text::Shaping::Advanced,
            ..canvas::Text::default()
        });
    }
    for (index, page) in rail.app.pages.iter().enumerate() {
        if motion
            .ghost
            .as_ref()
            .is_some_and(|ghost| ghost.id == page.metadata.id)
        {
            continue;
        }
        let Some(slot) = layout.visible_slot(index) else {
            continue;
        };
        let mut card = local(rail.card_bounds(index, bounds));
        let target = layout.top(index);
        card.y += motion.card_y(page.metadata.id, target) - target;
        if card.y + card.height < 0.0 || card.y > bounds.height {
            continue;
        }
        draw_card(
            &mut frame,
            page,
            slot + 1,
            card,
            index == rail.app.pages.active_index(),
            theme,
            1.0,
        );
    }
    let total = layout.total;
    if total > bounds.height && bounds.height > 0.0 {
        let height = rail.scroll_thumb_height(bounds);
        let top = rail.offset(bounds) / (total - bounds.height)
            * (bounds.height - height);
        let thumb_width = 4.0;
        let x = bounds.width - thumb_width;
        frame.fill_rectangle(
            Point::new(x, 0.0),
            Size::new(thumb_width, bounds.height),
            theme
                .extended_palette()
                .background
                .strong
                .color
                .scale_alpha(scrollbar_opacity),
        );
        frame.fill_rectangle(
            Point::new(x, top),
            Size::new(thumb_width, height),
            theme
                .extended_palette()
                .primary
                .base
                .color
                .scale_alpha(0.5 + 0.5 * scrollbar_opacity),
        );
    }
    vec![frame.into_geometry()]
}

fn draw_card(
    frame: &mut canvas::Frame,
    page: &EditorPage,
    number: usize,
    card: Rectangle,
    selected: bool,
    theme: &Theme,
    opacity: f32,
) {
    let palette = theme.extended_palette();
    let pair = if selected {
        palette.primary.weak
    } else {
        palette.background.base
    };
    let outline = canvas::Path::rounded_rectangle(
        card.position(),
        card.size(),
        6.0.into(),
    );
    frame.fill(&outline, pair.color.scale_alpha(opacity));
    frame.stroke(
        &outline,
        canvas::Stroke::default()
            .with_color(
                if selected {
                    accent()
                } else {
                    palette.background.strong.color
                }
                .scale_alpha(opacity),
            )
            .with_width(if selected { 2.0 } else { 1.0 }),
    );
    let paper = paper_bounds(card, page_size(page));
    frame.fill_rectangle(
        paper.position() + Vector::new(1.5, 2.0),
        paper.size(),
        Color::BLACK.scale_alpha(0.18 * opacity),
    );
    frame.fill_rectangle(
        paper.position(),
        paper.size(),
        Color::WHITE.scale_alpha(opacity),
    );
    if let Some(image) = page.thumbnail() {
        frame.draw_image(
            paper,
            iced::advanced::image::Image::new(image.clone()).opacity(opacity),
        );
    }
    // Basic shaping may pick the icon font when no system fonts are present.
    frame.fill_text(canvas::Text {
        content: number.to_string(),
        position: number_position(card),
        align_x: iced::widget::text::Alignment::Center,
        align_y: iced::alignment::Vertical::Top,
        size: 13.0.into(),
        color: pair.text.scale_alpha(opacity),
        shaping: iced::widget::text::Shaping::Advanced,
        ..canvas::Text::default()
    });
}

fn draw_card_annotations(
    renderer: &Renderer,
    page: &EditorPage,
    card: Rectangle,
    viewport: Rectangle,
) -> Option<canvas::Geometry> {
    let paper = paper_bounds(card, page_size(page));
    let clip = paper.intersection(&viewport)?;
    let view = fit_contain(
        page.size,
        PageRect::new(paper.x, paper.y, paper.width, paper.height),
    )?;
    let mut frame = canvas::Frame::with_bounds(renderer, clip);
    let scale = view.page_rect().width / page.size.width;
    // One preview layer keeps thumbnails cheap; text can cover later paths.
    for annotation in page.annotations.ordered_annotations() {
        // Keep thin marks legible at thumbnail size.
        draw_annotation_with_stroke_floor(
            &mut frame, view, annotation, scale, 1.0,
        );
    }
    Some(frame.into_geometry())
}

pub(in crate::app) fn thumbnail(
    page: &EditorPage,
    number: usize,
    selected: bool,
) -> Element<'_, Message> {
    let program = Thumbnail {
        page,
        number,
        selected,
        ink: false,
    };
    let mut tile = iced::widget::stack![
        Space::new().width(Fill).height(Fill),
        canvas(program).width(Fill).height(Fill),
    ];
    if !page.annotations.is_empty() {
        tile = tile.push(
            canvas(Thumbnail {
                ink: true,
                ..program
            })
            .width(Fill)
            .height(Fill),
        );
    }
    tile.clip(true).into()
}

#[derive(Clone, Copy)]
struct Thumbnail<'a> {
    page: &'a EditorPage,
    number: usize,
    selected: bool,
    ink: bool,
}

impl canvas::Program<Message> for Thumbnail<'_> {
    type State = ();

    fn draw(
        &self,
        (): &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let viewport = Rectangle::with_size(bounds.size());
        let card = viewport.shrink(2.0);
        if self.ink {
            return draw_card_annotations(renderer, self.page, card, viewport)
                .into_iter()
                .collect();
        }
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        draw_card(
            &mut frame,
            self.page,
            self.number,
            card,
            self.selected,
            theme,
            1.0,
        );
        vec![frame.into_geometry()]
    }
}

pub(super) struct AnnotationsLayer<'a> {
    pub(super) app: &'a FastFill,
}

impl canvas::Program<Message> for AnnotationsLayer<'_> {
    type State = ();

    fn draw(
        &self,
        (): &(),
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut geometry = Vec::new();
        let rail = Rail { app: self.app };
        let layout = rail.layout(bounds);
        let motion = self.app.rail_motion.borrow();
        for (index, page) in self.app.pages.iter().enumerate() {
            if motion
                .ghost
                .as_ref()
                .is_some_and(|ghost| ghost.id == page.metadata.id)
                || layout.visible_slot(index).is_none()
            {
                continue;
            }
            let mut card = rail.card_bounds(index, bounds);
            let target = layout.top(index);
            card.y += motion.card_y(page.metadata.id, target) - target;
            card.x -= bounds.x;
            card.y -= bounds.y;
            if card.y + card.height >= 0.0 && card.y <= bounds.height {
                geometry.extend(draw_card_annotations(
                    renderer,
                    page,
                    card,
                    Rectangle::with_size(bounds.size()),
                ));
            }
        }
        geometry
    }
}

pub(in crate::app) fn overlay(app: &FastFill) -> Option<Element<'_, Message>> {
    if !app.dragged_page.is_some_and(|drag| drag.moving)
        && app.rail_motion.borrow().ghost.is_none()
    {
        return None;
    }
    Some(
        iced::widget::stack![
            canvas(Floating { app, ink: false })
                .width(Fill)
                .height(Fill),
            canvas(Floating { app, ink: true }).width(Fill).height(Fill),
        ]
        .into(),
    )
}

struct Floating<'a> {
    app: &'a FastFill,
    ink: bool,
}

impl canvas::Program<Message> for Floating<'_> {
    type State = ();

    fn draw(
        &self,
        (): &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let motion = self.app.rail_motion.borrow();
        let ghost = self
            .app
            .dragged_page
            .filter(|drag| drag.moving)
            .and_then(|drag| {
                self.app.pages.iter().nth(drag.source).map(|page| {
                    (page.metadata.id, drag.position, drag.origin.size())
                })
            })
            .or_else(|| {
                motion
                    .ghost
                    .as_ref()
                    .map(|ghost| (ghost.id, ghost.position, ghost.size))
            });
        if let Some((id, position, size)) = ghost
            && let Some((index, page)) = self
                .app
                .pages
                .iter()
                .enumerate()
                .find(|(_, page)| page.metadata.id == id)
        {
            let position = position - Vector::new(bounds.x, bounds.y);
            let number = self
                .app
                .dragged_page
                .filter(|drag| drag.moving && drag.source == index)
                .map_or(index + 1, |drag| drag.target + 1);
            let card = Rectangle::new(position, size);
            if self.ink {
                return draw_card_annotations(
                    renderer,
                    page,
                    card,
                    Rectangle::with_size(bounds.size()),
                )
                .into_iter()
                .collect();
            }
            draw_card(&mut frame, page, number, card, true, theme, 0.82);
        }
        vec![frame.into_geometry()]
    }
}
