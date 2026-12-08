use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    Bounds, Context, EventEmitter, FontWeight, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, ParentElement as _, Path, PathBuilder, Pixels, Point, Render,
    StatefulInteractiveElement as _, Styled, Window, canvas, div, point, px,
};
use sektor_core::{NodeId, SizeUnit, SunburstArc, format_bytes, hit_test_sunburst};

use crate::theme::{ThemeColors, theme};

/// Interaction events emitted by [`SunburstView`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SunburstEvent {
    Hover(Option<NodeId>),
    DrillDown(NodeId),
    NavigateUp,
    ContextMenu(NodeId, Point<Pixels>),
}

/// Interactive 120 FPS concentric Sunburst chart rendered with GPUI canvas paths.
#[derive(Default)]
pub struct SunburstView {
    arcs: Vec<SunburstArc>,
    center_title: String,
    center_subtitle: String,
    can_go_up: bool,
    hovered_idx: Option<usize>,
    size_unit: SizeUnit,
    last_bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl SunburstView {
    /// Creates an empty [`SunburstView`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces the displayed Sunburst rings and center hub metadata.
    pub fn set_data(
        &mut self,
        arcs: Vec<SunburstArc>,
        center_title: String,
        center_subtitle: String,
        can_go_up: bool,
        size_unit: SizeUnit,
        cx: &mut Context<'_, Self>,
    ) {
        self.arcs = arcs;
        self.center_title = center_title;
        self.center_subtitle = center_subtitle;
        self.can_go_up = can_go_up;
        self.size_unit = size_unit;
        self.hovered_idx = None;
        cx.notify();
    }

    fn on_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<'_, Self>) {
        let (center_x, center_y, inner_r, ring_w) = ring_geometry(self.last_bounds.get());
        let (dx, dy) = (
            f32::from(ev.position.x) - center_x,
            f32::from(ev.position.y) - center_y,
        );
        let next = hit_test_sunburst(&self.arcs, dx, dy, inner_r, ring_w);
        if next != self.hovered_idx {
            self.hovered_idx = next;
            let node = next.and_then(|i| self.arcs.get(i)?.node_id);
            cx.emit(SunburstEvent::Hover(node));
            cx.notify();
        }
    }

    fn on_down(&mut self, ev: &MouseDownEvent, _: &mut Window, cx: &mut Context<'_, Self>) {
        let (center_x, center_y, inner_r, ring_w) = ring_geometry(self.last_bounds.get());
        if ring_w <= 0.0 {
            return;
        }
        let (dx, dy) = (
            f32::from(ev.position.x) - center_x,
            f32::from(ev.position.y) - center_y,
        );
        if ev.button == MouseButton::Left && dx.hypot(dy) < inner_r {
            if self.can_go_up {
                cx.emit(SunburstEvent::NavigateUp);
            }
            return;
        }
        let hit = hit_test_sunburst(&self.arcs, dx, dy, inner_r, ring_w);
        if let Some(id) = hit.and_then(|i| self.arcs.get(i)?.node_id) {
            let out = if ev.button == MouseButton::Right {
                SunburstEvent::ContextMenu(id, ev.position)
            } else {
                SunburstEvent::DrillDown(id)
            };
            cx.emit(out);
        }
    }
}

impl EventEmitter<SunburstEvent> for SunburstView {}

impl Render for SunburstView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let colors = theme(cx);
        let arcs = self.arcs.clone();
        let hovered = self.hovered_idx;
        let bounds_cell = Rc::clone(&self.last_bounds);
        let (_, _, inner_r, _) = ring_geometry(self.last_bounds.get());
        let hovered_arc = hovered.and_then(|i| self.arcs.get(i));
        let (title, sub, hint, hint_col) = if let Some(a) = hovered_arc {
            let sz = format_bytes(a.physical_size, self.size_unit);
            (
                a.label.clone(),
                sz,
                a.category.label(),
                colors.category_color(a.category),
            )
        } else {
            let up = if self.can_go_up { "↑ Up" } else { "" };
            (
                self.center_title.clone(),
                self.center_subtitle.clone(),
                up,
                colors.accent,
            )
        };
        let clickable = hovered_arc.is_some_and(|a| a.node_id.is_some())
            || (hovered_arc.is_none() && self.can_go_up);

        let title_el = div()
            .w_full()
            .truncate()
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(colors.foreground)
            .child(title);
        let hub = div()
            .max_w(px((inner_r * 1.65).clamp(96.0, 180.0)))
            .flex()
            .flex_col()
            .items_center()
            .text_xs()
            .text_center()
            .child(title_el)
            .child(div().text_color(colors.muted_foreground).child(sub))
            .child(div().text_color(hint_col).child(hint));
        let chart = canvas(
            move |b, _, _| bounds_cell.set(b),
            move |b, (), win, _| paint_sunburst(b, &arcs, hovered, colors, win),
        )
        .size_full();

        div()
            .id("sunburst-canvas")
            .relative()
            .size_full()
            .when(clickable, Styled::cursor_pointer)
            .on_mouse_move(cx.listener(Self::on_move))
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                if !*over && this.hovered_idx.take().is_some() {
                    cx.emit(SunburstEvent::Hover(None));
                    cx.notify();
                }
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_down))
            .child(chart)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(hub),
            )
    }
}

fn ring_geometry(bounds: Bounds<Pixels>) -> (f32, f32, f32, f32) {
    let c = bounds.center();
    let radius = (f32::from(bounds.size.width).min(f32::from(bounds.size.height)) * 0.46).max(0.0);
    let inner_r = radius * 0.28;
    let ring_w = (radius - inner_r) / 4.0;
    (f32::from(c.x), f32::from(c.y), inner_r, ring_w)
}

fn paint_sunburst(
    bounds: Bounds<Pixels>,
    arcs: &[SunburstArc],
    hovered: Option<usize>,
    colors: ThemeColors,
    window: &mut Window,
) {
    let (cx, cy, inner_r, ring_w) = ring_geometry(bounds);
    if ring_w <= 1.0 {
        return;
    }
    let order = (0..arcs.len())
        .filter(|&i| hovered != Some(i))
        .chain(hovered);
    for idx in order {
        let Some(arc) = arcs.get(idx) else { continue };
        let is_hov = hovered == Some(idx);
        let r_in = inner_r + f32::from(arc.depth.saturating_sub(1)) * ring_w + 0.75;
        let r_out = inner_r + f32::from(arc.depth) * ring_w - 0.75 + if is_hov { 1.0 } else { 0.0 };
        let gap = if arc.end_angle - arc.start_angle > 0.02 {
            0.004
        } else {
            0.0
        };
        let angles = (arc.start_angle + gap, arc.end_angle - gap);
        if let Some(path) = build_wedge((cx, cy), (r_in, r_out), angles) {
            let state = hovered.map(|h| h == idx);
            let color = colors.shade_chart(arc.category, arc.depth, arc.is_smaller_group, state);
            window.paint_path(path, color);
        }
    }
}

fn build_wedge(center: (f32, f32), radii: (f32, f32), angles: (f32, f32)) -> Option<Path<Pixels>> {
    let ((cx, cy), (r_in, r_out), (a0, a1)) = (center, radii, angles);
    let sweep = a1 - a0;
    if sweep <= 0.001 || r_out <= r_in + 0.5 {
        return None;
    }
    let mut steps = 3_u16;
    while f32::from(steps) * 0.06 < sweep && steps < 128 {
        steps += 1;
    }
    let pt = |r: f32, a: f32| point(px(cx + r * a.sin()), px(cy - r * a.cos()));
    let mut pb = PathBuilder::fill();
    pb.move_to(pt(r_out, a0));
    for s in 1..=steps {
        pb.line_to(pt(r_out, a0 + sweep * (f32::from(s) / f32::from(steps))));
    }
    pb.line_to(pt(r_in, a1));
    for s in (0..steps).rev() {
        pb.line_to(pt(r_in, a0 + sweep * (f32::from(s) / f32::from(steps))));
    }
    pb.close();
    pb.build().ok()
}
