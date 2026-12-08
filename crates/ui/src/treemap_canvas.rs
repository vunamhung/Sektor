use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, Bounds, ContentMask, Context, EventEmitter, Font, FontWeight, Hsla,
    InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    ParentElement as _, Pixels, Point, Render, SharedString, StatefulInteractiveElement as _,
    Styled, TextRun, Window, bounds, canvas, div, fill, point, px, rgb, size,
};
use sektor_core::{NodeId, SizeUnit, TreemapRect, format_bytes, hit_test_treemap};

use crate::theme::{ThemeColors, theme};

const GAP: f32 = 1.5;

/// Interaction events emitted by [`TreemapView`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TreemapEvent {
    Hover(Option<NodeId>),
    DrillDown(NodeId),
    ContextMenu(NodeId, Point<Pixels>),
}

/// Interactive 120 FPS squarified Treemap rendered with GPUI canvas quads and clipped labels.
#[derive(Default)]
pub struct TreemapView {
    rects: Vec<TreemapRect>,
    hovered_idx: Option<usize>,
    size_unit: SizeUnit,
    last_bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl TreemapView {
    /// Creates an empty [`TreemapView`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces the displayed Treemap tiles and byte formatting unit.
    pub fn set_data(
        &mut self,
        rects: Vec<TreemapRect>,
        size_unit: SizeUnit,
        cx: &mut Context<'_, Self>,
    ) {
        self.rects = rects;
        self.size_unit = size_unit;
        self.hovered_idx = None;
        cx.notify();
    }

    fn hit_at(&self, pos: Point<Pixels>) -> Option<usize> {
        let area = self.last_bounds.get();
        let (bw, bh) = (f32::from(area.size.width), f32::from(area.size.height));
        if bw <= 0.0 || bh <= 0.0 {
            return None;
        }
        let nx = (f32::from(pos.x) - f32::from(area.origin.x)) / bw;
        let ny = (f32::from(pos.y) - f32::from(area.origin.y)) / bh;
        ((0.0..=1.0).contains(&nx) && (0.0..=1.0).contains(&ny))
            .then(|| hit_test_treemap(&self.rects, nx, ny))
            .flatten()
    }

    fn on_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<'_, Self>) {
        let next = self.hit_at(ev.position);
        if next != self.hovered_idx {
            self.hovered_idx = next;
            let node = next.and_then(|i| self.rects.get(i)?.node_id);
            cx.emit(TreemapEvent::Hover(node));
            cx.notify();
        }
    }

    fn on_down(&mut self, ev: &MouseDownEvent, _: &mut Window, cx: &mut Context<'_, Self>) {
        let hit = self.hit_at(ev.position);
        if let Some(id) = hit.and_then(|i| self.rects.get(i)?.node_id) {
            let out = if ev.button == MouseButton::Right {
                TreemapEvent::ContextMenu(id, ev.position)
            } else {
                TreemapEvent::DrillDown(id)
            };
            cx.emit(out);
        }
    }
}

impl EventEmitter<TreemapEvent> for TreemapView {}

impl Render for TreemapView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let colors = theme(cx);
        let rects = self.rects.clone();
        let hovered = self.hovered_idx;
        let unit = self.size_unit;
        let bounds_cell = Rc::clone(&self.last_bounds);
        let hovered_rect = hovered.and_then(|i| self.rects.get(i));
        let clickable = hovered_rect.is_some_and(|r| r.node_id.is_some());

        let chart = canvas(
            move |area, _, _| bounds_cell.set(area),
            move |area, (), win, app| paint_treemap(area, &rects, hovered, unit, colors, win, app),
        )
        .size_full();
        let board = div()
            .id("treemap-canvas")
            .relative()
            .flex_1()
            .min_h_0()
            .rounded_lg()
            .overflow_hidden()
            .border_1()
            .border_color(colors.border)
            .bg(colors.surface)
            .when(clickable, Styled::cursor_pointer)
            .on_mouse_move(cx.listener(Self::on_move))
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                if !*over && this.hovered_idx.take().is_some() {
                    cx.emit(TreemapEvent::Hover(None));
                    cx.notify();
                }
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_down))
            .child(chart);

        let muted = colors.muted_foreground;
        let hint = if self.rects.is_empty() {
            "No items"
        } else {
            "Hover to inspect • Click to open"
        };
        let (left, right, l_col, r_col) = match hovered_rect {
            Some(r) => (
                format!("{} • {}", r.label, r.category.label()),
                format_bytes(r.physical_size, unit),
                colors.foreground,
                colors.category_color(r.category),
            ),
            None => (hint.to_owned(), String::new(), muted, muted),
        };
        let bar = div()
            .h(px(26.0))
            .px_3()
            .rounded_md()
            .bg(colors.surface_elevated)
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .text_xs()
            .child(div().min_w_0().truncate().text_color(l_col).child(left))
            .child(div().whitespace_nowrap().text_color(r_col).child(right));
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_2()
            .child(board)
            .child(bar)
    }
}

fn paint_treemap(
    area: Bounds<Pixels>,
    rects: &[TreemapRect],
    hovered: Option<usize>,
    unit: SizeUnit,
    colors: ThemeColors,
    window: &mut Window,
    cx: &mut App,
) {
    let (ox, oy) = (f32::from(area.origin.x), f32::from(area.origin.y));
    let (bw, bh) = (f32::from(area.size.width), f32::from(area.size.height));
    if bw <= 4.0 || bh <= 4.0 {
        return;
    }
    let font = window.text_style().font();
    let (dark_ink, light_ink): (Hsla, Hsla) = (rgb(0x0009_090B).into(), colors.accent_foreground);
    for (idx, rect) in rects.iter().enumerate() {
        let (tx, ty) = (ox + rect.x * bw + GAP, oy + rect.y * bh + GAP);
        let tw = (rect.w * bw - 2.0 * GAP).max(1.0);
        let th = (rect.h * bh - 2.0 * GAP).max(1.0);
        let tile = bounds(point(px(tx), px(ty)), size(px(tw), px(th)));
        let hov = hovered == Some(idx);
        let state = hovered.map(|h| h == idx);
        let bg = colors.shade_chart(rect.category, 1, rect.is_smaller_group, state);
        let (fg, bg_c) = (colors.foreground, colors.background);
        let border = (if hov { fg } else { bg_c }).opacity(if hov { 0.9 } else { 0.55 });
        let quad = fill(tile, bg)
            .corner_radii(px(4.0))
            .border_widths(px(if hov { 1.5 } else { 1.0 }))
            .border_color(border);
        window.paint_quad(quad);

        if tw > 64.0 && th > 28.0 {
            let ink = if bg.l > 0.62 { dark_ink } else { light_ink };
            let origin = point(px(tx + 6.0), px(ty + 4.0));
            let inset = bounds(origin, size(px(tw - 12.0), px(th - 8.0)));
            let mut bold = font.clone();
            bold.weight = FontWeight::SEMIBOLD;
            let name: SharedString = rect.label.replace(['\n', '\r'], " ").into();
            let sub =
                (th > 44.0).then(|| SharedString::from(format_bytes(rect.physical_size, unit)));
            window.with_content_mask(Some(ContentMask { bounds: inset }), |win| {
                let mut draw =
                    |pos: Point<Pixels>, txt: SharedString, pt: f32, fn_: Font, col: Hsla| {
                        let run = TextRun {
                            len: txt.len(),
                            font: fn_,
                            color: col,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let _ = win
                            .text_system()
                            .shape_line(txt, px(pt), &[run], None)
                            .paint(pos, px(pt + 3.0), win, cx);
                    };
                draw(origin, name, 12.0, bold, ink);
                if let Some(sz) = sub {
                    let pos2 = point(origin.x, origin.y + px(16.0));
                    draw(pos2, sz, 11.0, font.clone(), ink.opacity(0.84));
                }
            });
        }
    }
}
