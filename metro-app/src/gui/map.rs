//! 线路示意图：绘制线路、车站、站名，支持拖动平移、滚轮缩放、悬停与点击拾取，
//! 并可叠加行程高亮（带列车动画）、等时圈着色、中心性热力、搜索空间等图层。

use eframe::egui::{
    self, pos2, vec2, Align2, Color32, FontId, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2,
};
use metro_core::{Closures, Engine, Journey};

/// 视图状态（缩放与平移）
#[derive(Debug, Clone)]
pub struct MapView {
    pub zoom: f32,
    pub pan: Vec2,
    pub show_labels: bool,
}

impl Default for MapView {
    fn default() -> Self {
        Self { zoom: 1.0, pan: Vec2::ZERO, show_labels: true }
    }
}

/// 叠加图层
#[derive(Default)]
pub struct Overlay<'a> {
    /// 要高亮的行程；`primary` 指出主行程（加粗 + 列车动画）
    pub journeys: Vec<&'a Journey>,
    pub primary: Option<usize>,
    /// 所有行程都按主行程样式加粗（聚会地点：同时显示每个人的路线）
    pub bold_all: bool,
    /// 每站自定义填充色
    pub station_fill: Option<Vec<Option<Color32>>>,
    /// 每站半径倍数
    pub station_scale: Option<Vec<f32>>,
    /// 额外描边圆环（如割点）
    pub rings: Vec<(usize, Color32)>,
    /// 图钉标记（起/终/A/B…）
    pub markers: Vec<(usize, String, Color32)>,
    /// 高亮区间 (线路, 区间, 颜色)（如桥）
    pub seg_highlight: Vec<(usize, usize, Color32)>,
    /// 搜索空间（按出堆顺序）
    pub explored: Vec<usize>,
    /// 算法实验室中的路径
    pub lab_path: Vec<usize>,
    /// 每站附加文字（如“12分”）
    pub sublabels: Option<Vec<Option<String>>>,
    /// 淡化底图
    pub dim: bool,
    pub legend_title: String,
    pub legend: Vec<(Color32, String)>,
}

/// 交互结果
pub struct MapOutput {
    pub response: Response,
    pub hovered: Option<usize>,
    pub clicked: Option<usize>,
    pub hovered_seg: Option<(usize, usize)>,
    pub clicked_seg: Option<(usize, usize)>,
}

/// 线路颜色
pub fn route_color(e: &Engine, r: usize) -> Color32 {
    let [a, b, c] = e.net.routes[r].color;
    Color32::from_rgb(a, b, c)
}

/// 根据底色亮度选择黑/白文字
pub fn text_on(c: Color32) -> Color32 {
    let l = 0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32;
    if l > 150.0 {
        Color32::from_rgb(30, 30, 30)
    } else {
        Color32::WHITE
    }
}

/// 点到线段距离
fn dist_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
    (a + ab * t).distance(p)
}

/// 线性插值颜色
pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}

/// 热力色：0 → 浅黄，0.5 → 橙，1 → 深红
pub fn heat(t: f32) -> Color32 {
    let y = Color32::from_rgb(255, 240, 170);
    let o = Color32::from_rgb(253, 141, 60);
    let r = Color32::from_rgb(189, 0, 38);
    if t < 0.5 {
        lerp_color(y, o, t * 2.0)
    } else {
        lerp_color(o, r, (t - 0.5) * 2.0)
    }
}

/// 绘制并处理交互
pub fn show(
    ui: &mut Ui,
    view: &mut MapView,
    e: &Engine,
    closures: &Closures,
    ov: &Overlay,
    seg_pick: bool,
) -> MapOutput {
    let dark = ui.visuals().dark_mode;
    let (response, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
    let rect = response.rect;
    let painter = painter.with_clip_rect(rect);
    let bg = if dark { Color32::from_rgb(24, 27, 33) } else { Color32::from_rgb(247, 248, 250) };
    let ink = if dark { Color32::from_rgb(225, 228, 235) } else { Color32::from_rgb(40, 44, 52) };
    painter.rect_filled(rect, 0.0, bg);
    draw_grid(&painter, rect, dark);

    // ---------- 交互：拖动平移、滚轮/捏合缩放（以鼠标为中心） ----------
    if response.dragged() {
        view.pan += response.drag_delta();
    }
    if response.hovered() {
        let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta().y, i.zoom_delta()));
        let factor = pinch * (scroll * 0.0018).exp();
        if (factor - 1.0).abs() > 1e-4 {
            let nz = (view.zoom * factor).clamp(0.5, 10.0);
            let f = nz / view.zoom;
            if let Some(p) = response.hover_pos() {
                let d = p - rect.center();
                view.pan = view.pan * f + d * (1.0 - f);
            }
            view.zoom = nz;
        }
    }

    // ---------- 坐标变换 ----------
    let st = &e.net.stations;
    let (mut minx, mut maxx, mut miny, mut maxy) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
    for s in st {
        minx = minx.min(s.x);
        maxx = maxx.max(s.x);
        miny = miny.min(s.y);
        maxy = maxy.max(s.y);
    }
    let (ww, wh) = (maxx - minx + 4.4, maxy - miny + 2.4);
    let base = (rect.width() / ww).min(rect.height() / wh);
    let scale = base * view.zoom;
    // 顶部多留一点空间给“起/终”图钉
    let (cx, cy) = ((minx + maxx) / 2.0, (miny + maxy) / 2.0 - 0.35);
    let origin = rect.center() + view.pan;
    let pos: Vec<Pos2> = st.iter().map(|s| origin + vec2((s.x - cx) * scale, (s.y - cy) * scale)).collect();

    let lw = (scale * 0.11).clamp(3.0, 11.0);
    let r0 = (scale * 0.085).clamp(2.8, 7.5);
    let dim = |c: Color32| if ov.dim { lerp_color(bg, c, 0.28) } else { c };

    // ---------- 悬停拾取 ----------
    let hover_pos = response.hover_pos();
    let mut hovered = None;
    let mut hovered_seg = None;
    if let Some(p) = hover_pos {
        let mut best = (r0 + 9.0).max(11.0);
        for (i, &q) in pos.iter().enumerate() {
            let d = q.distance(p);
            if d < best {
                best = d;
                hovered = Some(i);
            }
        }
        if seg_pick && hovered.is_none() {
            let mut best = lw.max(7.0);
            for r in &e.net.routes {
                for k in 0..r.seg_m.len() {
                    let d = dist_to_segment(p, pos[r.stations[k]], pos[r.stations[k + 1]]);
                    if d < best {
                        best = d;
                        hovered_seg = Some((r.id, k));
                    }
                }
            }
        }
    }

    // ---------- 线路 ----------
    for r in &e.net.routes {
        let color = dim(route_color(e, r.id));
        let mut run: Vec<Pos2> = vec![pos[r.stations[0]]];
        for k in 0..r.seg_m.len() {
            let (a, b) = (pos[r.stations[k]], pos[r.stations[k + 1]]);
            if closures.segments.contains(&(r.id, k)) {
                if run.len() > 1 {
                    painter.add(Shape::line(std::mem::take(&mut run), Stroke::new(lw, color)));
                }
                let grey = Color32::from_gray(150);
                painter.extend(Shape::dashed_line(&[a, b], Stroke::new(lw * 0.5, grey), 6.0, 5.0));
                let m = a + (b - a) * 0.5;
                let s = lw * 0.9;
                let red = Stroke::new(2.5, Color32::from_rgb(220, 38, 38));
                painter.line_segment([m + vec2(-s, -s), m + vec2(s, s)], red);
                painter.line_segment([m + vec2(-s, s), m + vec2(s, -s)], red);
                run = vec![b];
            } else {
                if run.is_empty() {
                    run.push(a);
                }
                run.push(b);
            }
        }
        if run.len() > 1 {
            painter.add(Shape::line(run, Stroke::new(lw, color)));
        }
    }
    for &(r, k, c) in &ov.seg_highlight {
        let route = &e.net.routes[r];
        painter.line_segment([pos[route.stations[k]], pos[route.stations[k + 1]]], Stroke::new(lw * 0.45, c));
    }
    if let Some((r, k)) = hovered_seg {
        let route = &e.net.routes[r];
        let (a, b) = (pos[route.stations[k]], pos[route.stations[k + 1]]);
        painter.line_segment([a, b], Stroke::new(lw * 1.8, Color32::from_rgba_unmultiplied(220, 38, 38, 140)));
    }

    // ---------- 搜索空间（算法实验室） ----------
    let n_exp = ov.explored.len().max(1) as f32;
    for (k, &s) in ov.explored.iter().enumerate() {
        let t = 1.0 - k as f32 / n_exp;
        let c = Color32::from_rgba_unmultiplied(59, 130, 246, (80.0 + 150.0 * t) as u8);
        painter.circle_filled(pos[s], r0 * 2.7, c);
    }
    if ov.lab_path.len() > 1 {
        let pts: Vec<Pos2> = ov.lab_path.iter().map(|&s| pos[s]).collect();
        painter.add(Shape::line(pts.clone(), Stroke::new(lw * 2.2, bg)));
        painter.add(Shape::line(pts, Stroke::new(lw * 1.4, Color32::from_rgb(124, 58, 237))));
    }

    // ---------- 行程高亮 ----------
    let mut order: Vec<usize> = (0..ov.journeys.len()).filter(|&i| Some(i) != ov.primary).collect();
    order.extend(ov.primary);
    let mut emphasized = vec![false; st.len()];
    for i in order {
        let j = ov.journeys[i];
        let primary = Some(i) == ov.primary || ov.bold_all;
        let (w, casing) = if primary { (lw * 1.45, lw * 2.4) } else { (lw * 0.9, lw * 1.5) };
        for leg in &j.legs {
            let pts: Vec<Pos2> = leg.stations.iter().map(|&s| pos[s]).collect();
            let c = route_color(e, leg.route);
            let c = if primary { c } else { lerp_color(bg, c, 0.75) };
            painter.add(Shape::line(pts.clone(), Stroke::new(casing, bg)));
            painter.add(Shape::line(pts, Stroke::new(w, c)));
            if primary {
                for &s in &leg.stations {
                    emphasized[s] = true;
                }
            }
        }
    }

    // ---------- 车站 ----------
    for (i, s) in st.iter().enumerate() {
        let p = pos[i];
        let mul = ov.station_scale.as_ref().map(|v| v[i]).unwrap_or(1.0);
        let inter = s.is_interchange();
        let r = r0 * mul * if inter { 1.4 } else { 1.0 } * if emphasized[i] { 1.15 } else { 1.0 };
        let mut fill = if dark { Color32::from_rgb(40, 44, 52) } else { Color32::WHITE };
        if let Some(Some(c)) = ov.station_fill.as_ref().map(|v| v[i]) {
            fill = c;
        }
        let stroke_c = if inter {
            if dark { Color32::from_gray(220) } else { Color32::from_gray(45) }
        } else {
            route_color(e, s.routes[0].0)
        };
        let faded = ov.dim && !emphasized[i] && ov.station_fill.is_none();
        let (fill, stroke_c) = if faded { (lerp_color(bg, fill, 0.5), dim(stroke_c)) } else { (fill, stroke_c) };
        painter.circle(p, r, fill, Stroke::new(if inter { 2.2 } else { 1.8 }, stroke_c));
        if closures.stations.contains(&i) {
            let red = Stroke::new(2.4, Color32::from_rgb(220, 38, 38));
            let k = r * 1.25;
            painter.line_segment([p + vec2(-k, -k), p + vec2(k, k)], red);
            painter.line_segment([p + vec2(-k, k), p + vec2(k, -k)], red);
        }
    }
    for &(s, c) in &ov.rings {
        painter.circle_stroke(pos[s], r0 * 1.4 + 4.0, Stroke::new(2.5, c));
    }
    if let Some(h) = hovered {
        painter.circle_stroke(pos[h], r0 * 1.5 + 5.0, Stroke::new(2.0, ink.gamma_multiply(0.7)));
    }

    // ---------- 站名（贪心避让标注） ----------
    // 先放换乘站与高亮站，再放普通站；每个站名先试数据文件给的首选方位，
    // 若与已放置的站名或其他车站圆点重叠，再依次尝试其余 7 个方位，取第一个不冲突的。
    // 都冲突时：重要站仍按首选方位画出，普通站略去（悬停可看站名）。
    let fs = (scale * 0.26).clamp(9.5, 15.5);
    let dense = scale < 26.0;
    if view.show_labels {
        use metro_core::model::LabelSide;
        const SIDES: [LabelSide; 8] = [
            LabelSide::N,
            LabelSide::S,
            LabelSide::E,
            LabelSide::W,
            LabelSide::NE,
            LabelSide::SE,
            LabelSide::NW,
            LabelSide::SW,
        ];
        let mut order: Vec<usize> = (0..st.len()).collect();
        let is_important = |i: usize| st[i].is_interchange() || emphasized[i] || Some(i) == hovered;
        order.sort_by_key(|&i| (!is_important(i), i));
        let mut placed: Vec<Rect> = Vec::with_capacity(st.len());
        for i in order {
            let s = &st[i];
            let important = is_important(i);
            if dense && !important && ov.sublabels.is_none() {
                continue;
            }
            let sub = ov.sublabels.as_ref().and_then(|v| v[i].as_deref());
            let color = if ov.dim && !emphasized[i] { lerp_color(bg, ink, 0.45) } else { ink };
            let size = if s.is_interchange() || emphasized[i] { fs * 1.08 } else { fs };
            // 单行与双行（附加信息放第二行、居中）两种排版，按方位选用
            let one_line = painter.layout_no_wrap(
                match sub {
                    Some(sub) => format!("{} {sub}", s.name),
                    None => s.name.clone(),
                },
                FontId::proportional(size),
                color,
            );
            let two_line = sub.map(|sub| {
                let mut job =
                    egui::text::LayoutJob::simple(format!("{}\n{sub}", s.name), FontId::proportional(size), color, f32::INFINITY);
                job.halign = egui::Align::Center;
                painter.layout_job(job)
            });
            let gap = r0 * if s.is_interchange() { 1.4 } else { 1.0 } + 3.0;
            let rect_for = |side: LabelSide| {
                let (dx, dy) = side.offset();
                let anchor = pos[i] + vec2(dx, dy) * gap;
                let align = match side {
                    LabelSide::N => Align2::CENTER_BOTTOM,
                    LabelSide::S => Align2::CENTER_TOP,
                    LabelSide::E => Align2::LEFT_CENTER,
                    LabelSide::W => Align2::RIGHT_CENTER,
                    LabelSide::NE => Align2::LEFT_BOTTOM,
                    LabelSide::NW => Align2::RIGHT_BOTTOM,
                    LabelSide::SE => Align2::LEFT_TOP,
                    LabelSide::SW => Align2::RIGHT_TOP,
                };
                let g = match (&two_line, side) {
                    (Some(g), LabelSide::N | LabelSide::S) => g,
                    _ => &one_line,
                };
                (align.anchor_size(anchor, g.size()).expand(1.5), g.clone())
            };
            let free = |r: &Rect| {
                let shrunk = r.shrink(1.0);
                !placed.iter().any(|p| p.intersects(shrunk))
                    && !pos.iter().enumerate().any(|(j, &p)| j != i && shrunk.expand(r0 * 0.6).contains(p))
            };
            let preferred = s.label;
            let choice = std::iter::once(preferred)
                .chain(SIDES.into_iter().filter(|&x| x != preferred))
                .map(rect_for)
                .find(|(r, _)| free(r))
                .or_else(|| important.then(|| rect_for(preferred)));
            let Some((lr, galley)) = choice else { continue };
            placed.push(lr);
            painter.rect_filled(lr, 3.0, bg.gamma_multiply(0.82));
            // 居中对齐的 galley 其 rect.min.x = −宽/2，需要扣掉这段偏移
            painter.galley(lr.min + vec2(1.5, 1.5) - galley.rect.min.to_vec2(), galley, color);
        }
    }

    // ---------- 图钉标记 ----------
    for (s, text, c) in &ov.markers {
        draw_pin(&painter, pos[*s], text, *c, r0);
    }

    // ---------- 列车动画 ----------
    if let Some(j) = ov.primary.map(|i| ov.journeys[i]) {
        let mut pts: Vec<(Pos2, Color32)> = Vec::new();
        for leg in &j.legs {
            for &s in &leg.stations {
                pts.push((pos[s], route_color(e, leg.route)));
            }
        }
        let total: f32 = pts.windows(2).map(|w| w[0].0.distance(w[1].0)).sum();
        if total > 1.0 {
            let speed = 150.0;
            let t = ui.input(|i| i.time) as f32 * speed % (total + speed * 0.8);
            let mut acc = 0.0;
            let mut at = (pts.last().expect("非空").0, pts.last().expect("非空").1);
            for w in pts.windows(2) {
                let len = w[0].0.distance(w[1].0);
                if acc + len >= t && len > 0.0 {
                    let f = (t - acc) / len;
                    at = (w[0].0 + (w[1].0 - w[0].0) * f, w[1].1);
                    break;
                }
                acc += len;
            }
            painter.circle_filled(at.0, lw * 1.7, at.1.gamma_multiply(0.35));
            painter.circle(at.0, lw * 1.05, at.1, Stroke::new(2.0, Color32::WHITE));
            ui.ctx().request_repaint();
        }
    }

    // ---------- 图例、指北针 ----------
    draw_legend(&painter, rect, e, ov, bg, ink);
    let n = rect.right_bottom() + vec2(-26.0, -46.0);
    painter.text(n, Align2::CENTER_CENTER, "N", FontId::proportional(13.0), ink);
    painter.arrow(n + vec2(0.0, 26.0), vec2(0.0, -15.0), Stroke::new(1.6, ink));
    painter.text(
        rect.right_bottom() + vec2(-10.0, -8.0),
        Align2::RIGHT_BOTTOM,
        "示意图 · 非实际比例",
        FontId::proportional(11.0),
        ink.gamma_multiply(0.55),
    );

    let clicked = if response.clicked() { hovered } else { None };
    let clicked_seg = if response.clicked() { hovered_seg } else { None };
    MapOutput { response, hovered, clicked, hovered_seg, clicked_seg }
}

/// 背景网格
fn draw_grid(painter: &Painter, rect: Rect, dark: bool) {
    let c = if dark { Color32::from_rgb(32, 36, 43) } else { Color32::from_rgb(236, 238, 242) };
    let step = 40.0;
    let mut x = rect.left() - rect.left() % step;
    while x < rect.right() {
        painter.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], Stroke::new(1.0, c));
        x += step;
    }
    let mut y = rect.top() - rect.top() % step;
    while y < rect.bottom() {
        painter.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], Stroke::new(1.0, c));
        y += step;
    }
}

/// 图钉：圆头 + 尖脚，指向车站
fn draw_pin(painter: &Painter, p: Pos2, text: &str, c: Color32, r0: f32) {
    let head = p + vec2(0.0, -(r0 + 17.0));
    let rad = 11.5;
    painter.add(Shape::convex_polygon(
        vec![head + vec2(-6.5, 6.0), head + vec2(6.5, 6.0), p + vec2(0.0, -r0 * 0.6)],
        c,
        Stroke::NONE,
    ));
    painter.circle(head, rad, c, Stroke::new(2.0, Color32::WHITE));
    painter.text(head, Align2::CENTER_CENTER, text, FontId::proportional(12.5), text_on(c));
}

/// 左下角图例
fn draw_legend(painter: &Painter, rect: Rect, e: &Engine, ov: &Overlay, bg: Color32, ink: Color32) {
    let mut rows: Vec<(Color32, String, bool)> = Vec::new();
    let mut seen = Vec::new();
    for r in &e.net.routes {
        let name = r.name.trim_end_matches("北延段").to_string();
        if !seen.contains(&name) {
            seen.push(name.clone());
            rows.push((route_color(e, r.id), name, true));
        }
    }
    for (c, t) in &ov.legend {
        rows.push((*c, t.clone(), false));
    }
    let h = 20.0 * rows.len() as f32 + if ov.legend_title.is_empty() { 12.0 } else { 34.0 };
    let w = 168.0;
    // 左上角在各页面都是空白区域，不会遮挡站名
    let box_rect = Rect::from_min_size(rect.left_top() + vec2(12.0, 12.0), vec2(w, h));
    painter.rect(box_rect, 8.0, bg.gamma_multiply(0.92), Stroke::new(1.0, ink.gamma_multiply(0.15)), StrokeKind::Inside);
    let mut y = box_rect.top() + 10.0;
    if !ov.legend_title.is_empty() {
        painter.text(pos2(box_rect.left() + 10.0, y), Align2::LEFT_TOP, &ov.legend_title, FontId::proportional(12.5), ink);
        y += 22.0;
    }
    for (c, t, is_line) in rows {
        let x = box_rect.left() + 12.0;
        if is_line {
            painter.line_segment([pos2(x, y + 7.0), pos2(x + 22.0, y + 7.0)], Stroke::new(5.0, c));
        } else {
            painter.circle(pos2(x + 11.0, y + 7.0), 6.0, c, Stroke::new(1.0, ink.gamma_multiply(0.4)));
        }
        painter.text(pos2(x + 32.0, y + 7.0), Align2::LEFT_CENTER, t, FontId::proportional(12.0), ink);
        y += 20.0;
    }
}

/// 地图右上角的缩放按钮；返回是否被点击
pub fn zoom_buttons(ui: &mut Ui, rect: Rect, view: &mut MapView) {
    let size = vec2(34.0, 28.0);
    let mut y = rect.top() + 10.0;
    let x = rect.right() - size.x - 10.0;
    for (label, act) in [("+", 0), ("−", 1), ("⟲", 2), ("名", 3)] {
        let r = Rect::from_min_size(pos2(x, y), size);
        let tip = match act {
            0 => "放大",
            1 => "缩小",
            2 => "适应窗口",
            _ => "显示/隐藏站名",
        };
        if ui.put(r, egui::Button::new(label)).on_hover_text(tip).clicked() {
            match act {
                0 => view.zoom = (view.zoom * 1.25).min(10.0),
                1 => view.zoom = (view.zoom / 1.25).max(0.5),
                2 => {
                    view.zoom = 1.0;
                    view.pan = Vec2::ZERO;
                }
                _ => view.show_labels = !view.show_labels,
            }
        }
        y += size.y + 4.0;
    }
}
