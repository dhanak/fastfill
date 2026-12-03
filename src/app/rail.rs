use super::{FastFill, ImagePicker, Message};
use fastfill::annotations::Pointer;
#[cfg(test)]
use iced::Size;
use iced::time::{Duration, Instant};
use iced::widget::canvas;
use iced::{Point, Rectangle, Renderer, Theme, Vector, mouse, touch};

mod layout;
mod motion;
mod view;
pub(super) use layout::page_top;
pub(super) use motion::Motion;
pub(super) use view::{overlay, thumbnail, view};

// Three 40px actions, two 8px gaps and 8px padding on both sides.
pub(super) const WIDTH: f32 = 152.0;
const SCROLLBAR_WIDTH: f32 = 16.0;
const SCROLLBAR_IDLE: Duration = Duration::from_millis(750);
const DRAG_THRESHOLD: f32 = 4.0;

#[derive(Clone, Copy, Debug)]
pub(super) struct PageDrag {
    pub(super) source: usize,
    pub(super) target: usize,
    origin: Rectangle,
    bounds: Rectangle,
    position: Point,
    grab: Vector,
    moving: bool,
}

impl PageDrag {
    fn has_moved(self, pointer: Point) -> bool {
        let start = self.origin.position() + self.grab;
        self.moving
            || (pointer.x - start.x).hypot(pointer.y - start.y)
                >= DRAG_THRESHOLD
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Event {
    Start {
        index: usize,
        origin: Rectangle,
        pointer: Point,
        bounds: Rectangle,
    },
    Move {
        pointer: Point,
    },
    Finish {
        pointer: Option<Point>,
    },
    Scroll {
        offset: f32,
    },
}

pub(super) fn update(app: &mut FastFill, event: &Event) {
    match *event {
        Event::Start {
            index,
            origin,
            pointer,
            bounds,
        } if index < app.pages.len() && app.dragged_page.is_none() => {
            app.select_page(index);
            app.accept_text();
            app.cancel_interaction();
            app.dragged_page = Some(PageDrag {
                source: index,
                target: index,
                origin,
                bounds,
                position: origin.position(),
                grab: pointer - origin.position(),
                moving: false,
            });
        }
        Event::Move { pointer } => {
            let target = app.dragged_page.and_then(|drag| {
                (Rail { app }).drop_index_at(pointer, drag.bounds)
            });
            if let Some(drag) = &mut app.dragged_page {
                drag.moving = drag.has_moved(pointer);
                drag.position = pointer - drag.grab;
                if drag.moving
                    && let Some(target) =
                        target.filter(|i| *i < app.pages.len())
                {
                    drag.target = target;
                }
            }
        }
        Event::Finish { pointer } => {
            let target = app.dragged_page.and_then(|drag| {
                pointer.and_then(|point| {
                    (Rail { app }).drop_index_at(point, drag.bounds)
                })
            });
            if let Some(drag) = app.dragged_page.take()
                && let Some(target) = target
                && let Some(pointer) = pointer
            {
                // The valid gap is already visible; do not scroll it away.
                let offset = app.page_scroll;
                app.move_page(if drag.has_moved(pointer) {
                    target
                } else {
                    drag.source
                });
                app.page_scroll = offset;
            }
        }
        Event::Scroll { offset } if offset.is_finite() => {
            app.page_scroll = offset.max(0.0);
            let target = app.dragged_page.and_then(|drag| {
                (Rail { app })
                    .drop_index_at(drag.position + drag.grab, drag.bounds)
            });
            if let Some(drag) = &mut app.dragged_page
                && drag.moving
                && let Some(target) = target.filter(|i| *i < app.pages.len())
            {
                drag.target = target;
            }
        }
        _ => {}
    }
}

struct Rail<'a> {
    app: &'a FastFill,
}

#[derive(Default)]
struct RailState {
    pointer: Option<(Pointer, f32, bool)>,
    epoch: u64,
    fade_at: Option<Instant>,
    scrollbar_opacity: f32,
}

impl RailState {
    fn release_canceled_pointer(&mut self, app: &FastFill) {
        // A press and a move can share one event batch. Only a new epoch
        // with no live drag proves the capture was canceled.
        if self.epoch != app.input_epoch && app.dragged_page.is_none() {
            self.pointer = None;
        }
    }

    fn show_scrollbar(&mut self) {
        self.fade_at = Some(Instant::now() + SCROLLBAR_IDLE);
        self.scrollbar_opacity = 1.0;
    }

    fn redraw_scrollbar(
        &mut self,
        now: Instant,
        fade: Duration,
    ) -> Option<canvas::Action<Message>> {
        if self.pointer.is_some_and(|(_, _, reordering)| !reordering) {
            return None;
        }
        let fade_at = self.fade_at?;
        if now < fade_at {
            return Some(canvas::Action::request_redraw_at(fade_at));
        }
        let elapsed = now.saturating_duration_since(fade_at);
        if elapsed < fade {
            self.scrollbar_opacity =
                1.0 - elapsed.as_secs_f32() / fade.as_secs_f32();
            Some(canvas::Action::request_redraw())
        } else {
            self.fade_at = None;
            self.scrollbar_opacity = 0.0;
            None
        }
    }
}

impl Rail<'_> {
    fn scrollbar_hit(&self, point: Point, bounds: Rectangle) -> bool {
        bounds.contains(point)
            && point.x >= bounds.x + bounds.width - SCROLLBAR_WIDTH
            && self.max_offset(bounds) > 0.0
    }

    fn scroll(&self, offset: f32, bounds: Rectangle) -> Event {
        let offset = offset.clamp(0.0, self.max_offset(bounds));
        Event::Scroll { offset }
    }

    fn pointer_input(
        &self,
        state: &mut RailState,
        pointer: Pointer,
        phase: Phase,
        position: Option<Point>,
        bounds: Rectangle,
    ) -> Option<canvas::Action<Message>> {
        let position = position.filter(|p| p.x.is_finite() && p.y.is_finite());
        state.release_canceled_pointer(self.app);
        if matches!(phase, Phase::Press) {
            if state.pointer.is_some() {
                return Some(canvas::Action::capture());
            }
            let point = position?;
            state.epoch = self.app.input_epoch;
            if self.scrollbar_hit(point, bounds) {
                state.pointer = Some((pointer, point.y, false));
                state.show_scrollbar();
                return Some(canvas::Action::request_redraw().and_capture());
            }
            let index = self.index_at(point, bounds)?;
            state.pointer = Some((pointer, point.y, true));
            return Some(
                canvas::Action::publish(Message::PageRail(Event::Start {
                    index,
                    origin: self.shown_card_bounds(index, bounds),
                    pointer: point,
                    bounds,
                }))
                .and_capture(),
            );
        }
        let (owner, last_y, drag) = state.pointer?;
        if pointer != owner {
            return Some(canvas::Action::capture());
        }
        if matches!(phase, Phase::Move) {
            let point = position?;
            state.pointer = Some((owner, point.y, drag));
            let event = if drag {
                Event::Move { pointer: point }
            } else {
                let scale = self.max_offset(bounds)
                    / (bounds.height - self.scroll_thumb_height(bounds))
                        .max(1.0);
                self.scroll(
                    self.offset(bounds) + (point.y - last_y) * scale,
                    bounds,
                )
            };
            return Some(
                canvas::Action::publish(Message::PageRail(event)).and_capture(),
            );
        }
        state.pointer = None;
        if drag {
            let pointer = if matches!(phase, Phase::Release) {
                position
            } else {
                None
            };
            Some(
                canvas::Action::publish(Message::PageRail(Event::Finish {
                    pointer,
                }))
                .and_capture(),
            )
        } else {
            state.show_scrollbar();
            Some(canvas::Action::request_redraw().and_capture())
        }
    }
}

#[derive(Clone, Copy)]
enum Phase {
    Press,
    Move,
    Release,
    Lost,
}

impl canvas::Program<Message> for Rail<'_> {
    type State = RailState;

    fn update(
        &self,
        state: &mut RailState,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        if let canvas::Event::Window(iced::window::Event::RedrawRequested(at)) =
            event
        {
            state.release_canceled_pointer(self.app);
            let duration = motion::duration();
            let scrollbar = state.redraw_scrollbar(*at, duration);
            let animating = self
                .app
                .rail_motion
                .borrow_mut()
                .sync(self.app, bounds, *at, duration);
            return if animating {
                Some(canvas::Action::request_redraw())
            } else {
                scrollbar
            };
        }
        if self.app.image_picker != ImagePicker::Idle
            || !self.app.project.is_idle()
            || self.app.confirm_delete_all
            || self.app.confirm_delete_page
        {
            state.pointer = None;
            return None;
        }
        let (pointer, phase, position) = match event {
            canvas::Event::Mouse(event) => match event {
                mouse::Event::ButtonPressed(mouse::Button::Left) => {
                    (Pointer::Mouse, Phase::Press, cursor.position())
                }
                mouse::Event::ButtonReleased(mouse::Button::Left) => {
                    (Pointer::Mouse, Phase::Release, cursor.position())
                }
                mouse::Event::CursorMoved { position } => {
                    (Pointer::Mouse, Phase::Move, Some(*position))
                }
                mouse::Event::WheelScrolled { delta }
                    if cursor.is_over(bounds)
                        && (state.pointer.is_none()
                            || self.app.dragged_page.is_some()) =>
                {
                    let y = match delta {
                        mouse::ScrollDelta::Lines { y, .. } => y * 36.0,
                        mouse::ScrollDelta::Pixels { y, .. } => *y,
                    };
                    if self.max_offset(bounds) > 0.0 {
                        state.show_scrollbar();
                    }
                    return Some(
                        canvas::Action::publish(Message::PageRail(
                            self.scroll(self.offset(bounds) - y, bounds),
                        ))
                        .and_capture(),
                    );
                }
                _ => return None,
            },
            canvas::Event::Touch(event) => {
                let (id, phase, position) = match *event {
                    touch::Event::FingerPressed { id, position } => {
                        (id, Phase::Press, position)
                    }
                    touch::Event::FingerMoved { id, position } => {
                        (id, Phase::Move, position)
                    }
                    touch::Event::FingerLifted { id, position } => {
                        (id, Phase::Release, position)
                    }
                    touch::Event::FingerLost { id, position } => {
                        (id, Phase::Lost, position)
                    }
                };
                (Pointer::Touch(id.0), phase, Some(position))
            }
            _ => return None,
        };
        let over_track = pointer == Pointer::Mouse
            && matches!(phase, Phase::Move)
            && position.is_some_and(|point| self.scrollbar_hit(point, bounds));
        if over_track {
            state.show_scrollbar();
        }
        self.pointer_input(state, pointer, phase, position, bounds)
            .or_else(|| over_track.then(canvas::Action::request_redraw))
    }

    fn draw(
        &self,
        state: &RailState,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        view::draw(self, renderer, theme, bounds, state.scrollbar_opacity)
    }

    fn mouse_interaction(
        &self,
        _: &RailState,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if self.app.dragged_page.is_some() {
            mouse::Interaction::Grabbing
        } else if cursor.is_over(bounds) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::None
        }
    }
}

#[cfg(test)]
mod tests;
