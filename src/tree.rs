use crate::{
    archive::{Archive, Person},
    layout::{CARD, Layout, Step},
    palette::{self, INK, PAPER},
};
use eframe::egui::{
    self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, vec2,
};

const FOCUS_SCALE: f32 = 1.;

#[derive(Clone, Copy)]
pub struct Camera {
    pub scale: f32,
    pan: Vec2,
}

impl Default for Camera {
    fn default() -> Self {
        // Start as if the focus person had just been focused.
        Self {
            scale: FOCUS_SCALE,
            pan: Vec2::ZERO,
        }
    }
}

impl Camera {
    pub fn center(&mut self) {
        self.pan = Vec2::ZERO;
    }
    pub fn focus(&mut self) {
        self.center();
        self.scale = self.scale.max(0.65);
    }
    /// Centre the focus card at a zoom where names and portraits are easy to read.
    pub fn frame(&mut self) {
        self.center();
        self.scale = FOCUS_SCALE;
    }
    /// Whether the view already is as `frame` leaves it, allowing for a
    /// pixel of panning and a percent of zoom.
    pub fn is_framed(&self) -> bool {
        self.pan.length() < 1. && (self.scale / FOCUS_SCALE - 1.).abs() < 0.01
    }
    fn fit(&mut self, area: Rect, bounds: Rect, focus: Vec2) {
        let available = area.size() * 0.94;
        self.scale = (available.x / bounds.width())
            .min(available.y / bounds.height())
            .clamp(0.00001, 1.);
        self.pan = (focus - bounds.center().to_vec2()) * self.scale;
    }
    pub fn zoom(&mut self, factor: f32, anchor: Vec2) {
        let scale = (self.scale * factor).clamp(0.00001, 2.5);
        self.pan = anchor + (self.pan - anchor) * (scale / self.scale);
        self.scale = scale;
    }
}

/// Looks up a portrait: `None` without one, `Some(None)` while it loads or
/// when `load` is false and the picture has not been loaded yet.
pub type Portraits<'a> = dyn FnMut(&str, bool) -> Option<Option<egui::TextureId>> + 'a;

const PHOTO: f32 = 56.;
const PHOTO_MARGIN: f32 = 10.;
// Below this zoom the pictures are too small to recognise, so none are loaded.
const PHOTO_SCALE: f32 = 0.3;

/// What a click in the tree asks for.
pub enum Pick {
    /// A single click chooses the person shown in the side panel.
    Choose(String),
    /// A double click makes the person the focus of the tree.
    Focus(String),
}

pub struct Transition {
    /// The previous tree that fades out, or `None` when only the camera moves.
    old: Option<(Layout, String)>,
    from: Camera,
    target: Camera,
    anchor: Vec2,
    start: Option<f64>,
}

impl Transition {
    pub fn new(
        old_layout: Layout,
        old_id: String,
        next: &str,
        from: Camera,
        target: Camera,
    ) -> Self {
        let anchor = old_layout
            .positions
            .get(next)
            .copied()
            .unwrap_or(Vec2::ZERO);
        Self {
            old: Some((old_layout, old_id)),
            from,
            target,
            anchor,
            start: None,
        }
    }
    /// Move the camera within the same tree.
    pub fn camera(from: Camera, target: Camera) -> Self {
        Self {
            old: None,
            from,
            target,
            anchor: Vec2::ZERO,
            start: None,
        }
    }
    /// Where the camera ends up.
    #[cfg(test)]
    pub fn target(&self) -> Camera {
        self.target
    }
    fn sample(&self, t: f32) -> (Camera, Camera) {
        let t = t.clamp(0., 1.);
        let ease = t * t * (3. - 2. * t);
        let start_pan = self.from.pan + self.anchor * self.from.scale;
        let pan = start_pan + (self.target.pan - start_pan) * ease;
        let scale = self.from.scale + (self.target.scale - self.from.scale) * ease;
        (
            Camera {
                pan: pan - self.anchor * scale,
                scale,
            },
            Camera { pan, scale },
        )
    }
}

pub fn show(
    ui: &mut Ui,
    db: &Archive,
    p: &Person,
    chosen: &str,
    layout: &Layout,
    marked: &std::collections::HashSet<String>,
    fit: bool,
    camera: &mut Camera,
    transition: &mut Option<Transition>,
    portraits: &mut Portraits,
    keys: bool,
) -> Option<Pick> {
    let (area, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    let focus = layout.positions[&p.id];
    if fit && let Some(bounds) = layout.bounds {
        *transition = None;
        camera.fit(area, bounds, focus);
    }
    let painter = ui.painter_at(area);
    painter.rect_filled(area, 0, PAPER);
    if response.dragged() {
        *transition = None;
        camera.pan += response.drag_delta();
    }
    if response.hovered()
        && let Some(mouse) = response.hover_pos()
    {
        let factor = ui.input(|i| {
            let pinch = i.zoom_delta();
            if pinch != 1. {
                pinch
            } else {
                (i.smooth_scroll_delta.y * 0.006).exp()
            }
        });
        if factor != 1. {
            *transition = None;
            camera.zoom(factor, mouse - area.center());
        }
    }
    let keyed = if keys {
        keyboard(ui, layout, &p.id, chosen, area, camera, transition)
    } else {
        None
    };
    let mut opacity = 1.;
    if let Some(motion) = transition {
        let now = ui.input(|i| i.time);
        let elapsed = (now - *motion.start.get_or_insert(now)) / 0.300;
        if elapsed < 1. {
            let t = elapsed as f32;
            let (old, current) = motion.sample(t);
            *camera = current;
            if let Some((old_layout, old_id)) = &motion.old {
                opacity = t * t * (3. - 2. * t);
                let mut outgoing = painter.clone();
                outgoing.multiply_opacity(1. - opacity);
                paint_tree(
                    &outgoing,
                    &response,
                    db,
                    &db.people[old_id],
                    "",
                    old_layout,
                    marked,
                    old,
                    false,
                    portraits,
                );
            }
            ui.ctx().request_repaint();
        } else {
            *camera = motion.target;
            *transition = None;
            // Let the toolbar update to the final view.
            ui.ctx().request_repaint();
        }
    }
    let mut painter = painter;
    painter.multiply_opacity(opacity);
    paint_tree(
        &painter, &response, db, p, chosen, layout, marked, *camera, true, portraits,
    )
    .or(keyed)
}

/// Arrow keys move the chosen card and Return focuses it. The view glides
/// just enough to keep the chosen card on screen.
fn keyboard(
    ui: &Ui,
    layout: &Layout,
    focus_id: &str,
    chosen: &str,
    area: Rect,
    camera: &mut Camera,
    transition: &mut Option<Transition>,
) -> Option<Pick> {
    let from = if layout.positions.contains_key(chosen) {
        chosen
    } else {
        focus_id
    };
    let (step, enter) = ui.input_mut(|i| {
        use egui::{Key, Modifiers};
        let step = [
            (Key::ArrowLeft, Step::Left),
            (Key::ArrowRight, Step::Right),
            (Key::ArrowUp, Step::Up),
            (Key::ArrowDown, Step::Down),
        ]
        .into_iter()
        .find(|(key, _)| i.consume_key(Modifiers::NONE, *key))
        .map(|(_, step)| step);
        (step, i.consume_key(Modifiers::NONE, Key::Enter))
    });
    if enter {
        return Some(Pick::Focus(from.to_owned()));
    }
    let next = layout.neighbour(from, step?)?;
    let view = transition.as_ref().map_or(*camera, |m| m.target);
    let offset = layout.positions[next] - layout.positions[focus_id];
    let card = Rect::from_center_size(
        area.center() + view.pan + offset * view.scale,
        CARD * view.scale,
    );
    let inner = area.shrink(24.);
    let shift = |lo: f32, hi: f32, min: f32, max: f32| {
        if lo < min {
            min - lo
        } else if hi > max {
            max - hi
        } else {
            0.
        }
    };
    let delta = vec2(
        shift(card.left(), card.right(), inner.left(), inner.right()),
        shift(card.top(), card.bottom(), inner.top(), inner.bottom()),
    );
    if delta != Vec2::ZERO {
        let mut target = view;
        target.pan += delta;
        *transition = Some(Transition::camera(*camera, target));
    }
    Some(Pick::Choose(next.to_owned()))
}

fn paint_tree(
    painter: &egui::Painter,
    response: &egui::Response,
    db: &Archive,
    p: &Person,
    chosen: &str,
    layout: &Layout,
    marked: &std::collections::HashSet<String>,
    camera: Camera,
    interactive: bool,
    portraits: &mut Portraits,
) -> Option<Pick> {
    let area = response.rect;
    let focus = layout.positions[&p.id];
    let origin = area.center() + camera.pan;
    let pitch = 32. * camera.scale;
    if pitch > 13. {
        let mut x = area.left() + (origin.x - area.left()).rem_euclid(pitch);
        while x < area.right() {
            let mut y = area.top() + (origin.y - area.top()).rem_euclid(pitch);
            while y < area.bottom() {
                painter.circle_filled(egui::pos2(x, y), 0.85, palette::GRID);
                y += pitch;
            }
            x += pitch;
        }
    }
    let screen = |v: Vec2| origin + (v - focus) * camera.scale;
    let world = Rect::from_two_pos(
        ((area.min - origin) / camera.scale + focus).to_pos2(),
        ((area.max - origin) / camera.scale + focus).to_pos2(),
    );
    let overview = camera.scale < 0.24;
    let mut roles = std::collections::HashMap::new();
    let mut highlighted = Vec::new();
    for (group, origin) in [(&p.origins, true), (&p.households, false)] {
        for fid in group {
            let f = &db.families[fid];
            for (members, role) in [
                (&f.adults, if origin { "Förälder" } else { "Partner" }),
                (&f.children, if origin { "Syskon" } else { "Barn" }),
            ] {
                for member in members {
                    roles.insert(member.as_str(), role);
                }
            }
            if let Some(range) = layout.family_edges.get(fid) {
                highlighted.extend_from_slice(&layout.edges[range.clone()]);
            }
        }
    }
    let draw = |edges: &[[Vec2; 2]], color, width| {
        for &[a, b] in edges {
            if Rect::from_two_pos(a.to_pos2(), b.to_pos2()).intersects(world) {
                painter.line_segment([screen(a), screen(b)], Stroke::new(width, color));
            }
        }
    };
    let branch_width = (camera.scale * 1.8).clamp(0.8, 2.6);
    let hover_id = response
        .hover_pos()
        .filter(|_| interactive && !response.dragged())
        .and_then(|mouse| {
            let at = (mouse - origin) / camera.scale + focus;
            layout
                .positions
                .iter()
                .find(|(_, pos)| Rect::from_center_size(pos.to_pos2(), CARD).contains(at.to_pos2()))
                .map(|(id, _)| id.as_str())
        });
    let trace = hover_id.map(|id| layout.trace(id));
    // While a path is shown, the other lines step back.
    let fade = |c: Color32| if trace.is_some() { c.gamma_multiply(0.3) } else { c };
    // Long lines to children far to the side are drawn faintly.
    let (faint, plain): (Vec<_>, Vec<_>) = layout
        .edges
        .iter()
        .enumerate()
        .partition(|(i, _)| layout.faint.contains(i));
    let plain: Vec<[Vec2; 2]> = plain.into_iter().map(|(_, e)| *e).collect();
    let faint: Vec<[Vec2; 2]> = faint.into_iter().map(|(_, e)| *e).collect();
    draw(&faint, fade(palette::LINE.gamma_multiply(0.35)), branch_width * 0.8);
    draw(&plain, fade(palette::LINE), branch_width);
    draw(&highlighted, fade(INK), branch_width);
    if let Some(path) = &trace {
        let hover_width = (branch_width + 1.25).max(2.5);
        for (family, range) in &path.families {
            let close = p.origins.iter().chain(&p.households).any(|id| id == family);
            let color = if close { INK } else { palette::SAGE_EDGE };
            draw(&path.edges[range.clone()], color, hover_width);
        }
        response
            .clone()
            .on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    if !overview {
        for &junction in &layout.ancestor_junctions {
            if world.contains(junction.to_pos2()) {
                painter.circle_filled(
                    screen(junction),
                    (2.6 * camera.scale).clamp(1.3, 4.),
                    palette::SAGE_EDGE,
                );
            }
        }
    }
    let mut markers = egui::Mesh::default();
    let mut selection = None;
    let mut chosen_rect = None;
    let pick = |id: &str| {
        if response.double_clicked() {
            Some(Pick::Focus(id.to_owned()))
        } else if response.clicked() {
            Some(Pick::Choose(id.to_owned()))
        } else {
            None
        }
    };
    let view = world.expand2(CARD * 0.5);
    for (id, &pos) in &layout.positions {
        if !view.contains(pos.to_pos2()) {
            continue;
        }
        let focused = id == &p.id;
        let rect = Rect::from_center_size(screen(pos), (CARD * camera.scale).max(vec2(1., 1.)));
        let hovered = hover_id == Some(id.as_str());
        let on_path = trace
            .as_ref()
            .is_some_and(|t| t.people.contains(id.as_str()));
        let person = &db.people[id];
        let female = person.sex == Some('F');
        let outline = if female {
            palette::ROSE_EDGE
        } else {
            palette::SAGE_EDGE
        };
        let focus_fill = if female { palette::PLUM } else { INK };
        let emphasized = hovered || roles.contains_key(id.as_str()) || layout.is_side_relative(id);
        let fill = if focused {
            focus_fill
        } else if emphasized {
            if female { palette::ROSE } else { palette::SAGE }
        } else if female {
            palette::ROSE_TINT
        } else {
            palette::SAGE_TINT
        };
        if id == chosen {
            chosen_rect = Some(rect);
        }
        let border_width = if on_path { 3.0 } else { 1.0 };
        let flagged = marked.contains(id);
        if overview {
            // Zoomed out the flagged cards get a wide frame to stand out.
            if flagged {
                markers.add_colored_rect(rect.expand(3.), palette::MARK);
            }
            markers.add_colored_rect(rect, outline);
            let interior = rect.shrink(border_width);
            if interior.is_positive() {
                markers.add_colored_rect(interior, fill);
            }
            if hovered {
                selection = selection.or_else(|| pick(id));
            }
            continue;
        }
        painter.rect_filled(
            rect.translate(vec2(0., 2.) * camera.scale),
            6.,
            Color32::from_black_alpha(12),
        );
        painter.rect(
            rect,
            6.,
            fill,
            Stroke::new(border_width, outline),
            StrokeKind::Inside,
        );
        if flagged {
            painter.rect_stroke(
                rect.expand(1.),
                7.,
                Stroke::new(3.5_f32, palette::MARK),
                StrokeKind::Outside,
            );
        }
        let fg = if focused { palette::SURFACE } else { INK };
        let s = camera.scale;
        // Text placement depends only on whether a portrait exists, so it
        // stays put while the picture loads.
        let mut left = 10.;
        if let Some(picture) = portraits(id, s >= PHOTO_SCALE) {
            left = PHOTO_MARGIN + PHOTO + 10.;
            let photo = Rect::from_min_size(
                rect.min + vec2(PHOTO_MARGIN, (CARD.y - PHOTO) * 0.5) * s,
                vec2(PHOTO, PHOTO) * s,
            );
            let corner = 4. * s;
            match picture {
                Some(texture) => {
                    painter.add(
                        egui::epaint::RectShape::filled(photo, corner, Color32::WHITE)
                            .with_texture(
                                texture,
                                Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)),
                            ),
                    );
                }
                None => {
                    painter.rect_filled(photo, corner, Color32::from_black_alpha(16));
                }
            }
        }
        let clipped = painter.with_clip_rect(painter.clip_rect().intersect(rect.shrink(5. * s)));
        let card_text = |text: &str, size, y, align, rows, color| {
            card_text(&clipped, rect, s, left, text, size, y, align, rows, color)
        };
        let relation = if focused {
            "Fokusperson"
        } else {
            roles
                .get(id.as_str())
                .copied()
                .unwrap_or_else(|| layout.relation_label(id))
        };
        let relation_color = if focused {
            palette::SURFACE
        } else {
            palette::MUTED
        };
        card_text(
            relation,
            10.,
            7.,
            Align2::LEFT_TOP,
            1,
            relation_color,
        );
        card_text(
            &person.name,
            14.,
            21.,
            Align2::LEFT_TOP,
            2,
            fg,
        );
        card_text(
            &person.lifespan(),
            11.,
            CARD.y - 6.,
            Align2::LEFT_BOTTOM,
            1,
            fg,
        );
        if hovered {
            selection = selection.or_else(|| pick(id));
        }
    }
    if overview {
        painter.add(egui::Shape::mesh(markers));
        painter.circle_stroke(screen(focus), 6., Stroke::new(1.7_f32, INK));
    }
    if let Some(rect) = chosen_rect {
        let width = if overview { 1.5 } else { 2.5 };
        painter.rect_stroke(
            rect.expand(width),
            if overview { 1. } else { 8. },
            Stroke::new(width, Color32::BLACK),
            StrokeKind::Outside,
        );
    }
    selection
}

// Lay out glyphs at a fixed resolution so zoom cannot change line breaks or spacing.
fn card_text(
    painter: &egui::Painter,
    rect: Rect,
    zoom: f32,
    left: f32,
    text: &str,
    font_size: f32,
    y: f32,
    align: Align2,
    rows: usize,
    color: Color32,
) {
    const RESOLUTION: f32 = 2.0;
    let mut job = egui::text::LayoutJob::simple(
        text.to_owned(),
        FontId::proportional(font_size * RESOLUTION),
        color,
        (CARD.x - left - 10.) * RESOLUTION,
    );
    job.wrap.max_rows = rows;
    let galley = painter.layout_job(job);
    let offset = align.anchor_size(Pos2::ZERO, galley.size()).min;
    let mut shape = egui::Shape::galley(offset, galley, color);
    shape.transform(egui::emath::TSTransform::new(
        rect.min.to_vec2() + vec2(left, y) * zoom,
        zoom / RESOLUTION,
    ));
    painter.add(shape);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transition_keeps_clicked_card_aligned_between_both_views() {
        let mut layout = Layout::default();
        let delta = vec2(190., 132.);
        layout.positions.insert("child".into(), delta);
        let from = Camera {
            scale: 0.8,
            pan: vec2(12., 28.),
        };
        let mut target = from;
        target.frame();
        let motion = Transition::new(layout, "parent".into(), "child", from, target);
        for t in [0., 0.25, 0.5, 0.75, 1.] {
            let (old, new) = motion.sample(t);
            assert!((old.pan + delta * old.scale - new.pan).length() < 0.001);
        }
        assert!((motion.sample(0.).0.pan - from.pan).length() < 0.001);
        let end = motion.sample(1.).1;
        assert_eq!((end.pan, end.scale), (Vec2::ZERO, FOCUS_SCALE));
    }
    #[test]
    fn includes_all_generations_and_excludes_disconnected_people() {
        let db=crate::archive::parse("0 @A@ INDI\n1 FAMS @1@\n0 @B@ INDI\n1 FAMC @1@\n1 FAMS @2@\n0 @C@ INDI\n1 FAMC @2@\n1 FAMS @3@\n0 @D@ INDI\n1 FAMC @3@\n0 @E@ INDI").unwrap();
        let layout = Layout::build(&db, "@A@");
        assert_eq!(layout.positions.len(), 4);
        assert!(layout.positions.contains_key("@C@"));
        assert!(layout.positions.contains_key("@D@"));
        assert!(!layout.positions.contains_key("@E@"));
        assert!(Layout::build(&db, "@A@").positions.contains_key("@D@"));
        assert!(Layout::build(&db, "@D@").positions.contains_key("@B@"));
        for (id, pos) in &layout.positions {
            assert!(layout.bounds.unwrap().contains(pos.to_pos2()));
            for (other, q) in &layout.positions {
                if id != other {
                    assert!((pos.x - q.x).abs() >= CARD.x || (pos.y - q.y).abs() >= CARD.y);
                }
            }
        }
    }

    #[test]
    fn overview_contains_archive_and_focus_returns_to_readable_scale() {
        let area = Rect::from_min_size(egui::pos2(240., 80.), vec2(790., 650.));
        let bounds = Rect::from_min_size(egui::pos2(300., 200.), vec2(52_000., 36_000.));
        let focus = vec2(10_000., 8_000.);
        let mut camera = Camera::default();
        camera.fit(area, bounds, focus);
        for corner in [bounds.min, bounds.max] {
            assert!(
                area.contains(
                    area.center() + camera.pan + (corner.to_vec2() - focus) * camera.scale
                )
            );
        }
        camera.focus();
        assert_eq!(camera.pan, Vec2::ZERO);
        assert!(camera.scale >= 0.65);
    }
    #[test]
    fn starts_framed_like_the_focus_button() {
        let mut framed = Camera::default();
        framed.zoom(0.5, vec2(40., 0.));
        framed.frame();
        let start = Camera::default();
        assert_eq!((start.pan, start.scale), (framed.pan, framed.scale));
        assert!(start.is_framed());
        let mut moved = start;
        moved.pan.x += 0.5;
        assert!(moved.is_framed());
        moved.pan.x += 2.;
        assert!(!moved.is_framed());
        let mut zoomed = start;
        zoomed.zoom(1.25, Vec2::ZERO);
        assert!(!zoomed.is_framed());
    }
    #[test]
    fn zoom_preserves_anchor_and_center_preserves_scale() {
        let mut camera = Camera {
            scale: 1.2,
            pan: vec2(50., -40.),
        };
        let anchor = vec2(100., 100.);
        let before = (anchor - camera.pan) / camera.scale;
        camera.zoom(1.25, anchor);
        assert!(((anchor - camera.pan) / camera.scale - before).length() < 0.001);
        camera.center();
        assert_eq!(camera.pan, Vec2::ZERO);
        assert_eq!(camera.scale, 1.5);
    }
}
