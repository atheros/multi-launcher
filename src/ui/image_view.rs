use super::*;
use gpui_component::checkbox::Checkbox;
use std::{sync::Arc, time::Instant};

#[derive(IntoElement)]
pub(super) struct ImageView(pub Arc<RenderImage>);

impl RenderOnce for ImageView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        window.use_keyed_state(("image-view", self.0.id.0), cx, |_, _| Viewer::new(self.0))
    }
}

impl Viewer {
    fn new(image: Arc<RenderImage>) -> Self {
        Self {
            image,
            viewport: Bounds::default(),
            zoom: None,
            pan: Point::default(),
            drag: None,
            nearest: false,
            sampled: None,
            sampling: None,
            last_frame: Instant::now(),
        }
    }
}

struct Viewer {
    image: Arc<RenderImage>,
    viewport: Bounds<Pixels>,
    // Physical display pixels per source pixel. None fits the pane on resize.
    zoom: Option<f32>,
    pan: Point<Pixels>,
    drag: Option<Point<Pixels>>,
    nearest: bool,
    sampled: Option<(Sample, Arc<RenderImage>)>,
    sampling: Option<Task<()>>,
    last_frame: Instant,
}

impl Viewer {
    fn scale(&self, dpi: f32) -> f32 {
        self.zoom.unwrap_or_else(|| {
            let size = self.image.size(0);
            let viewport = self.viewport.size;
            let fit = (viewport.width / px(size.width.0 as f32))
                .min(viewport.height / px(size.height.0 as f32));
            (dpi * fit).clamp(0.01, 64.)
        })
    }

    fn image_size(&self, dpi: f32) -> Size<Pixels> {
        let scale = self.scale(dpi) / dpi;
        self.image.size(0).map(|d| px(d.0 as f32 * scale))
    }

    fn constrain(&mut self, dpi: f32) {
        let size = self.image_size(dpi);
        let limit = size.center() - self.viewport.size.center();
        let clamp = |v: Pixels, limit: Pixels| {
            let max = limit.max(px(0.));
            v.clamp(-max, max)
        };
        self.pan = point(clamp(self.pan.x, limit.x), clamp(self.pan.y, limit.y));
    }

    fn zoom_at(&mut self, factor: f32, position: Point<Pixels>, dpi: f32) {
        let old = self.scale(dpi);
        let new = (old * factor).clamp(0.01, 64.);
        let offset = position - self.viewport.center();
        self.pan = offset - (offset - self.pan).map(|v| v * (new / old));
        self.zoom = Some(new);
        self.constrain(dpi);
    }

    fn toolbar(&self, dpi: f32, cx: &mut Context<Self>) -> Div {
        let zoom = |id, label, tip, factor| {
            Button::new(id)
                .small()
                .ghost()
                .label(label)
                .tooltip(tip)
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.zoom_at(factor, view.viewport.center(), dpi);
                    cx.notify();
                }))
        };
        row()
            .flex_wrap()
            .gap_1()
            .px_2()
            .py_1()
            .bg(rgb(PANEL))
            .border_b_1()
            .border_color(rgb(EDGE))
            .child(zoom("zoom-out", "−", tr("Zoom Out"), 0.8))
            .child(
                text(format!("{:.0}%", self.scale(dpi) * 100.))
                    .text_center()
                    .text_size(px(12.))
                    .w(px(52.)),
            )
            .child(zoom("zoom-in", "+", tr("Zoom In"), 1.25))
            .child(
                Button::new("one-to-one")
                    .small()
                    .ghost()
                    .label("1:1")
                    .tooltip(tr("Actual Size"))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.zoom = Some(1.);
                        view.pan = Point::default();
                        cx.notify();
                    })),
            )
            .child(
                icon_button(
                    "fit",
                    "maximize",
                    tr("Fit to window"),
                    if self.zoom.is_none() { BLUE } else { MUTED },
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    view.zoom = None;
                    view.pan = Point::default();
                    cx.notify();
                })),
            )
            .child(
                Checkbox::new("nearest")
                    .small()
                    .label(tr("Nearest neighbour"))
                    .checked(self.nearest)
                    .on_change(cx.listener(|view, checked, _, cx| {
                        view.nearest = *checked;
                        view.sampled = None;
                        view.sampling = None;
                        cx.notify();
                    })),
            )
    }

    fn surface(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dpi = window.scale_factor();
        self.constrain(dpi);
        let size = self.image_size(dpi);
        let origin = self.viewport.size.center() + self.pan - size.center();
        let bounds = Bounds::new(origin, size);
        let mut displayed = self.image.clone();
        let mut area = bounds;
        if self.nearest
            && let Some(mut sample) = Sample::new(self.viewport.size, bounds, dpi)
        {
            let mut ready = false;
            if let Some((previous, data)) = &self.sampled
                && previous.region == sample.region
            {
                displayed = data.clone();
                area = sample.region.visible;
                ready = true;
                if self.image.frame_count() > 1 && window.is_window_active() && !cx.reduce_motion()
                {
                    window.request_animation_frame();
                    if self.last_frame.elapsed() >= Duration::from(self.image.delay(previous.frame))
                    {
                        sample.frame = (previous.frame + 1) % self.image.frame_count();
                        ready = false;
                    }
                }
            }
            // Only one worker at a time, even while the pointer is moving.
            if !ready && self.sampling.is_none() {
                let image = self.image.clone();
                self.sampling = Some(cx.spawn(async move |this, cx| {
                    let result = cx
                        .background_spawn(async move { sample.render(&image) })
                        .await;
                    let _ = this.update(cx, |view, cx| {
                        view.sampling = None;
                        view.sampled = Some((sample, Arc::new(result)));
                        view.last_frame = Instant::now();
                        cx.notify();
                    });
                }));
            }
        }
        let viewport = self.viewport;
        let owner = cx.weak_entity();
        div()
            .flex_1()
            .min_h_0()
            .relative()
            .overflow_hidden()
            .cursor(if self.drag.is_some() {
                CursorStyle::ClosedHand
            } else {
                CursorStyle::OpenHand
            })
            .on_scroll(cx.listener(move |view, e: &ScrollEvent, _, cx| {
                let dy = f32::from(e.delta.pixel_delta(px(24.)).y);
                view.zoom_at((dy / 160.).clamp(-1., 1.).exp(), e.position, dpi);
                cx.stop_propagation();
                cx.notify();
            }))
            .on_pinch(cx.listener(move |view, e: &PinchEvent, _, cx| {
                view.zoom_at(1. + e.delta, e.position, dpi);
                cx.stop_propagation();
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, e: &MouseDownEvent, _, cx| {
                    view.drag = Some(e.position - view.pan);
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |view, e: &MouseMoveEvent, _, cx| {
                if let Some(origin) = view.drag {
                    if e.dragging() {
                        view.pan = e.position - origin;
                        view.constrain(dpi);
                    } else {
                        view.drag = None;
                    }
                    cx.notify();
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::release))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::release))
            .child(
                canvas(
                    move |bounds, win, _| {
                        if bounds != viewport {
                            win.on_next_frame(move |_, cx| {
                                let _ = owner.update(cx, |view, cx| {
                                    view.viewport = bounds;
                                    cx.notify();
                                });
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .size_full(),
            )
            .when(viewport.size.width > px(0.), |pane| {
                pane.child(
                    img(displayed)
                        .absolute()
                        .left(area.origin.x)
                        .top(area.origin.y)
                        .w(area.size.width)
                        .h(area.size.height)
                        .object_fit(ObjectFit::Fill)
                        .id("image-preview"),
                )
            })
    }

    fn release(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.drag.take().is_some() {
            cx.notify();
        }
    }
}

impl Render for Viewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        col()
            .size_full()
            .child(self.toolbar(window.scale_factor(), cx))
            .child(self.surface(window, cx))
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Region {
    image: Bounds<Pixels>,
    visible: Bounds<Pixels>,
    dpi: f32,
}

#[derive(Clone, Copy)]
struct Sample {
    region: Region,
    frame: usize,
}

impl Sample {
    fn new(viewport: Size<Pixels>, image: Bounds<Pixels>, dpi: f32) -> Option<Self> {
        let visible = image.intersect(&Bounds::new(Point::default(), viewport));
        if visible.size.width <= px(0.) || visible.size.height <= px(0.) {
            return None;
        }
        Some(Self {
            region: Region {
                image,
                visible,
                dpi,
            },
            frame: 0,
        })
    }

    // GPUI uses linear filtering. Sample only the visible area at display resolution,
    // so even 64x zoom never allocates a full-size enlarged image.
    fn render(self, image: &RenderImage) -> RenderImage {
        let Region {
            image: bounds,
            visible,
            dpi,
        } = self.region;
        let src = image.size(self.frame);
        let bytes = image.as_bytes(self.frame).unwrap();
        let dest = visible
            .size
            .map(|v| (f32::from(v) * dpi).round().clamp(1., 8192.) as u32);
        let offset = visible.origin - bounds.origin;
        let indices = |count: u32, start: Pixels, len: Pixels, full: Pixels, pixels: i32| {
            (0..count).map(move |i| {
                let t = (start + len * ((i as f32 + 0.5) / count as f32)) / full;
                ((t * pixels as f32) as usize).min(pixels as usize - 1)
            })
        };
        let xs: Vec<_> = indices(
            dest.width,
            offset.x,
            visible.size.width,
            bounds.size.width,
            src.width.0,
        )
        .collect();
        let mut out = image::RgbaImage::new(dest.width, dest.height);
        let rows = out.chunks_exact_mut(dest.width as usize * 4);
        for (row, y) in rows.zip(indices(
            dest.height,
            offset.y,
            visible.size.height,
            bounds.size.height,
            src.height.0,
        )) {
            let base = y * src.width.0 as usize;
            for (pixel, x) in row.chunks_exact_mut(4).zip(&xs) {
                let i = (base + x) * 4;
                pixel.copy_from_slice(&bytes[i..i + 4]);
            }
        }
        RenderImage::new(vec![image::Frame::new(out)])
    }
}

#[cfg(test)]
mod tests {
    use super::{Arc, Bounds, RenderImage, Sample, Viewer, point, px, size};

    #[test]
    fn fit_zoom_and_pan_respect_the_viewport_and_display_scale() {
        let frame = image::Frame::new(image::RgbaImage::new(200, 100));
        let mut view = Viewer::new(Arc::new(RenderImage::new(vec![frame])));
        view.viewport = Bounds::new(point(px(30.), px(10.)), size(px(100.), px(100.)));
        assert!(!view.nearest);
        assert_eq!(view.scale(2.), 1.);
        assert_eq!(view.image_size(2.), size(px(100.), px(50.)));
        view.zoom_at(2., point(px(105.), px(60.)), 2.);
        assert_eq!(view.pan, point(px(-25.), px(0.)));
        view.pan = point(px(500.), px(-500.));
        view.constrain(2.);
        assert_eq!(view.pan, point(px(50.), px(0.)));
    }

    #[test]
    fn nearest_samples_only_visible_pixels_without_blending() {
        let pixels = image::RgbaImage::from_raw(2, 1, vec![1, 2, 3, 4, 5, 6, 7, 8]).unwrap();
        let source = RenderImage::new(vec![image::Frame::new(pixels)]);
        let bounds = Bounds::new(point(px(-1.), px(0.)), size(px(4.), px(2.)));
        let sample = Sample::new(size(px(3.), px(1.)), bounds, 2.).unwrap();
        let result = sample.render(&source);
        assert_eq!(result.size(0).width.0, 6);
        assert_eq!(result.size(0).height.0, 2);
        let row = [
            1, 2, 3, 4, 1, 2, 3, 4, 5, 6, 7, 8, 5, 6, 7, 8, 5, 6, 7, 8, 5, 6, 7, 8,
        ];
        assert_eq!(result.as_bytes(0).unwrap(), row.repeat(2));
    }
}
