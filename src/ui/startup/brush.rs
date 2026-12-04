//! Antialiased gradient geometry for the launch scene, built as one egui mesh per frame.
//!
//! The CPU rasterizer interpolates premultiplied vertex colours linearly, so a linear gradient is
//! exact when every triangle stays between two neighbouring stops. Shapes are therefore cut into
//! bands at the stops, and every outline gets a one-pixel feather for antialiasing.

use egui::{
    Color32, Mesh, Pos2, Vec2,
    epaint::{Vertex, WHITE_UV},
    vec2,
};

/// A premultiplied colour with components in `0..=1`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Ink([f32; 4]);

impl Ink {
    pub(super) const CLEAR: Self = Self([0.; 4]);

    /// An opaque palette colour at `opacity`.
    pub(super) fn new(color: Color32, opacity: f32) -> Self {
        let opacity = opacity.clamp(0., 1.);
        let [r, g, b, _] = color.to_array();
        Self([
            f32::from(r) / 255. * opacity,
            f32::from(g) / 255. * opacity,
            f32::from(b) / 255. * opacity,
            opacity,
        ])
    }

    pub(super) fn times(self, opacity: f32) -> Self {
        let opacity = opacity.clamp(0., 1.);
        Self(self.0.map(|channel| channel * opacity))
    }

    fn lerp(self, other: Self, fraction: f32) -> Self {
        let mut mixed = self.0;
        for (channel, target) in mixed.iter_mut().zip(other.0) {
            *channel += (target - *channel) * fraction;
        }
        Self(mixed)
    }

    pub(super) fn visible(self) -> bool {
        self.0[3] > 0.002
    }

    pub(super) fn color(self) -> Color32 {
        let [r, g, b, a] = self
            .0
            .map(|channel| (channel.clamp(0., 1.) * 255.).round() as u8);
        Color32::from_rgba_premultiplied(r.min(a), g.min(a), b.min(a), a)
    }
}

/// Colour stops at positions in `0..=1`, sorted by position.
pub(super) type Stops<'a> = &'a [(f32, Ink)];

fn sample(stops: Stops, position: f32) -> Ink {
    let Some(&(first_at, first)) = stops.first() else {
        return Ink::CLEAR;
    };
    if position <= first_at {
        return first;
    }
    for pair in stops.windows(2) {
        let (from_at, from) = pair[0];
        let (to_at, to) = pair[1];
        if position <= to_at {
            let length = to_at - from_at;
            return if length <= f32::EPSILON {
                to
            } else {
                from.lerp(to, (position - from_at) / length)
            };
        }
    }
    stops[stops.len() - 1].1
}

/// How a convex shape is painted.
pub(super) enum Fill<'a> {
    Solid(Ink),
    /// A gradient along the line from `from` to `to`, constant beyond its ends.
    Linear {
        from: Pos2,
        to: Pos2,
        stops: Stops<'a>,
    },
}

impl Fill<'_> {
    fn position(&self, point: Pos2) -> f32 {
        match self {
            Fill::Solid(_) => 0.,
            Fill::Linear { from, to, .. } => {
                let axis = *to - *from;
                (point - *from).dot(axis) / axis.length_sq().max(f32::EPSILON)
            }
        }
    }

    fn at(&self, point: Pos2) -> Ink {
        match self {
            Fill::Solid(ink) => *ink,
            Fill::Linear { stops, .. } => sample(stops, self.position(point)),
        }
    }

    fn breaks(&self) -> impl Iterator<Item = f32> + '_ {
        let stops: Stops = match self {
            Fill::Solid(_) => &[],
            Fill::Linear { stops, .. } => stops,
        };
        stops.iter().map(|(at, _)| *at)
    }
}

/// The part of the plane where `(point - origin) · normal >= 0`.
#[derive(Clone, Copy)]
pub(super) struct HalfPlane {
    pub(super) origin: Pos2,
    pub(super) normal: Vec2,
}

impl HalfPlane {
    fn distance(self, point: Pos2) -> f32 {
        (point - self.origin).dot(self.normal)
    }
}

/// Splits a convex polygon where the linear `value` crosses `level`. The two halves share their
/// cut vertices exactly, so neighbouring bands meet without seams.
fn split(polygon: &[Pos2], value: impl Fn(Pos2) -> f32, level: f32) -> (Vec<Pos2>, Vec<Pos2>) {
    let mut below = Vec::with_capacity(polygon.len() + 2);
    let mut above = Vec::with_capacity(polygon.len() + 2);
    for (index, &point) in polygon.iter().enumerate() {
        let next = polygon[(index + 1) % polygon.len()];
        let (here, there) = (value(point) - level, value(next) - level);
        if here <= 0. {
            below.push(point);
        }
        if here >= 0. {
            above.push(point);
        }
        if (here < 0. && there > 0.) || (here > 0. && there < 0.) {
            let cut = point + (next - point) * (here / (here - there));
            below.push(cut);
            above.push(cut);
        }
    }
    (below, above)
}

fn signed_area(polygon: &[Pos2]) -> f32 {
    polygon
        .iter()
        .zip(polygon.iter().cycle().skip(1))
        .map(|(a, b)| a.x * b.y - b.x * a.y)
        .sum::<f32>()
        * 0.5
}

/// Outward miter offsets of a closed polygon, or of an open polyline when `closed` is false.
fn miters(points: &[Pos2], closed: bool) -> Vec<Vec2> {
    let count = points.len();
    let outward = if closed && signed_area(points) < 0. {
        -1.
    } else {
        1.
    };
    let normal = |from: Pos2, to: Pos2| {
        let edge = (to - from).normalized();
        vec2(edge.y, -edge.x) * outward
    };
    (0..count)
        .map(|index| {
            let previous = if index > 0 {
                Some(index - 1)
            } else {
                closed.then_some(count - 1)
            };
            let next = if index + 1 < count {
                Some(index + 1)
            } else {
                closed.then_some(0)
            };
            let before = previous.map(|other| normal(points[other], points[index]));
            let after = next.map(|other| normal(points[index], points[other]));
            match (before, after) {
                (Some(before), Some(after)) => {
                    let sum = before + after;
                    if sum.length_sq() < 1e-6 {
                        return before;
                    }
                    let direction = sum.normalized();
                    direction / direction.dot(before).max(0.25)
                }
                (Some(only), None) | (None, Some(only)) => only,
                (None, None) => Vec2::ZERO,
            }
        })
        .collect()
}

fn deduplicated(points: &[Pos2]) -> Vec<Pos2> {
    let mut result: Vec<Pos2> = Vec::with_capacity(points.len());
    for &point in points {
        if result
            .last()
            .is_none_or(|last| last.distance_sq(point) > 1e-6)
        {
            result.push(point);
        }
    }
    while result.len() > 2 && result[0].distance_sq(result[result.len() - 1]) <= 1e-6 {
        result.pop();
    }
    result
}

/// Points around a rounded rectangle, clockwise on screen from the top edge.
pub(super) fn rounded_rect(center: Pos2, half: Vec2, radius: f32, corner: usize) -> Vec<Pos2> {
    let radius = radius.clamp(0., half.x.min(half.y));
    let inner = half - Vec2::splat(radius);
    let mut points = Vec::with_capacity(4 * (corner + 1));
    for (quadrant, (sx, sy)) in [(1., -1.), (1., 1.), (-1., 1.), (-1., -1.)]
        .into_iter()
        .enumerate()
    {
        let corner_center = center + vec2(sx * inner.x, sy * inner.y);
        let start = -std::f32::consts::FRAC_PI_2 + quadrant as f32 * std::f32::consts::FRAC_PI_2;
        for step in 0..=corner {
            let angle = start + std::f32::consts::FRAC_PI_2 * step as f32 / corner as f32;
            points.push(corner_center + radius * vec2(angle.cos(), angle.sin()));
        }
    }
    points
}

/// Points around an ellipse.
pub(super) fn ellipse(center: Pos2, radius: Vec2, segments: usize) -> Vec<Pos2> {
    (0..segments)
        .map(|step| {
            let angle = std::f32::consts::TAU * step as f32 / segments as f32;
            center + vec2(radius.x * angle.cos(), radius.y * angle.sin())
        })
        .collect()
}

pub(super) struct Brush {
    mesh: Mesh,
    /// One physical pixel in points.
    pub(super) pixel: f32,
}

impl Brush {
    pub(super) fn new(pixels_per_point: f32) -> Self {
        Self {
            mesh: Mesh::default(),
            pixel: 1. / pixels_per_point.max(0.25),
        }
    }

    pub(super) fn finish(self) -> Mesh {
        self.mesh
    }

    /// Segments for a curve of `radius` points, about one per three pixels of its length.
    pub(super) fn segments(&self, radius: f32, least: usize, most: usize) -> usize {
        ((std::f32::consts::TAU * radius / self.pixel / 3.) as usize).clamp(least, most)
    }

    /// Segments for a rounded corner of `radius` points.
    pub(super) fn corner(&self, radius: f32) -> usize {
        ((radius / self.pixel).sqrt() * 1.6).clamp(2., 14.) as usize
    }

    fn vertex(&mut self, pos: Pos2, ink: Ink) -> u32 {
        let index = self.mesh.vertices.len() as u32;
        self.mesh.vertices.push(Vertex {
            pos,
            uv: WHITE_UV,
            color: ink.color(),
        });
        index
    }

    fn fan(&mut self, polygon: &[Pos2], fill: &Fill) {
        if polygon.len() < 3 {
            return;
        }
        // A clear band, such as the glint away from its stripe, costs the rasterizer as much as
        // a visible one.
        if polygon.iter().all(|point| !fill.at(*point).visible()) {
            return;
        }
        let first = self.mesh.vertices.len() as u32;
        for &point in polygon {
            self.vertex(point, fill.at(point));
        }
        for index in 1..polygon.len() as u32 - 1 {
            self.mesh
                .add_triangle(first, first + index, first + index + 1);
        }
    }

    /// Fills a convex polygon, optionally only the part inside `clip`.
    pub(super) fn fill(&mut self, outline: &[Pos2], fill: &Fill, clip: Option<HalfPlane>) {
        let mut polygon = deduplicated(outline);
        if let Some(clip) = clip {
            polygon = deduplicated(&split(&polygon, |point| clip.distance(point), 0.).1);
        }
        if polygon.len() < 3 {
            return;
        }
        let offsets = miters(&polygon, true);
        let half = self.pixel * 0.5;
        let inner: Vec<Pos2> = polygon
            .iter()
            .zip(&offsets)
            .map(|(point, offset)| *point - *offset * half)
            .collect();

        let positions: Vec<f32> = inner.iter().map(|point| fill.position(*point)).collect();
        let lowest = positions.iter().copied().fold(f32::MAX, f32::min);
        let highest = positions.iter().copied().fold(f32::MIN, f32::max);
        let mut rest = inner;
        for level in fill.breaks() {
            if level <= lowest || level >= highest {
                continue;
            }
            let (band, above) = split(&rest, |point| fill.position(point), level);
            self.fan(&deduplicated(&band), fill);
            rest = above;
        }
        self.fan(&deduplicated(&rest), fill);

        let first = self.mesh.vertices.len() as u32;
        for (point, offset) in polygon.iter().zip(&offsets) {
            let inside = *point - *offset * half;
            self.vertex(inside, fill.at(inside));
            self.vertex(*point + *offset * half, Ink::CLEAR);
        }
        let count = polygon.len() as u32;
        for index in 0..count {
            let next = (index + 1) % count;
            let (a, b) = (first + 2 * index, first + 2 * next);
            self.mesh.add_triangle(a, a + 1, b + 1);
            self.mesh.add_triangle(a, b + 1, b);
        }
    }

    /// Concentric rings of `segments` points around `center`: each `(radius, ink)` is one ring,
    /// with radii in fractions of `radius`. A first ring at 0 is the centre point.
    fn rings(&mut self, center: Pos2, radius: Vec2, rings: &[(f32, Ink)], segments: usize) {
        if rings.len() < 2 || radius.x <= 0. || radius.y <= 0. {
            return;
        }
        let mut previous: Option<(u32, bool)> = None;
        for &(fraction, ink) in rings {
            let first = self.mesh.vertices.len() as u32;
            let point = fraction <= 0.;
            if point {
                self.vertex(center, ink);
            } else {
                for step in 0..segments {
                    let angle = std::f32::consts::TAU * step as f32 / segments as f32;
                    let offset = vec2(radius.x * angle.cos(), radius.y * angle.sin()) * fraction;
                    self.vertex(center + offset, ink);
                }
            }
            if let Some((before, was_point)) = previous {
                let count = segments as u32;
                for step in 0..count {
                    let next = (step + 1) % count;
                    if was_point {
                        self.mesh.add_triangle(before, first + step, first + next);
                    } else {
                        self.mesh
                            .add_triangle(before + step, first + step, first + next);
                        self.mesh
                            .add_triangle(before + step, first + next, before + next);
                    }
                }
            }
            previous = Some((first, point));
        }
    }

    /// A web of rings around `center` at absolute `radii`, each of `segments` points coloured
    /// by `ink(ring, point)`. A first radius of 0 is the centre point.
    pub(super) fn web(
        &mut self,
        center: Pos2,
        radii: &[f32],
        segments: usize,
        ink: impl Fn(usize, Pos2) -> Ink,
    ) {
        let mut previous: Option<(u32, bool)> = None;
        for (ring, &radius) in radii.iter().enumerate() {
            let first = self.mesh.vertices.len() as u32;
            let point = radius <= 0.;
            if point {
                self.vertex(center, ink(ring, center));
            } else {
                for step in 0..segments {
                    let angle = std::f32::consts::TAU * step as f32 / segments as f32;
                    let at = center + radius * vec2(angle.cos(), angle.sin());
                    self.vertex(at, ink(ring, at));
                }
            }
            if let Some((before, was_point)) = previous {
                let count = segments as u32;
                for step in 0..count {
                    let next = (step + 1) % count;
                    if was_point {
                        self.mesh.add_triangle(before, first + step, first + next);
                    } else {
                        self.mesh
                            .add_triangle(before + step, first + step, first + next);
                        self.mesh
                            .add_triangle(before + step, first + next, before + next);
                    }
                }
            }
            previous = Some((first, point));
        }
    }

    /// A soft glow whose opacity follows `stops` from the centre to the edge. The rasterizer
    /// pays for every triangle, so the glow uses only as many rings and segments as its size
    /// needs: a soft gradient hides the polygon.
    pub(super) fn glow(&mut self, center: Pos2, radius: Vec2, stops: Stops) {
        let size = radius.x.max(radius.y);
        let count = if size < 12. { 1 } else { 8 };
        let mut rings = [(0., Ink::CLEAR); 9];
        for (index, ring) in rings.iter_mut().take(count + 1).enumerate() {
            let fraction = index as f32 / count as f32;
            *ring = (fraction, sample(stops, fraction));
        }
        let segments = self.segments(size, 8, 96) / 2;
        self.rings(center, radius, &rings[..=count], segments.max(8));
    }

    /// A blurred rounded rectangle, such as a soft shadow. The blur spreads `blur` points across
    /// the outline with a bell-shaped falloff.
    pub(super) fn soft_rect(&mut self, center: Pos2, half: Vec2, radius: f32, blur: f32, ink: Ink) {
        let blur = blur.max(self.pixel);
        let core = (half - Vec2::splat(blur * 0.5)).max(Vec2::splat(0.5));
        let core_radius = (radius - blur * 0.5).max(0.);
        let corner = self.corner(radius + blur);
        let rings = [(0., 1.), (0.33, 0.78), (0.67, 0.28), (1., 0.)];
        let mut previous: Option<u32> = None;
        for (spread, strength) in rings {
            let grow = blur * spread;
            let outline =
                rounded_rect(center, core + Vec2::splat(grow), core_radius + grow, corner);
            let count = outline.len() as u32;
            let first = self.mesh.vertices.len() as u32;
            for point in outline {
                self.vertex(point, ink.times(strength));
            }
            match previous {
                None => {
                    for index in 1..count - 1 {
                        self.mesh
                            .add_triangle(first, first + index, first + index + 1);
                    }
                }
                Some(before) => {
                    for index in 0..count {
                        let next = (index + 1) % count;
                        self.mesh
                            .add_triangle(before + index, first + index, first + next);
                        self.mesh
                            .add_triangle(before + index, first + next, before + next);
                    }
                }
            }
            previous = Some(first);
        }
    }

    /// A line along `points`, closed into a loop when `closed`. `ink` colours each point.
    pub(super) fn stroke(
        &mut self,
        points: &[Pos2],
        closed: bool,
        width: f32,
        ink: impl Fn(Pos2) -> Ink,
    ) {
        let points = deduplicated(points);
        if points.len() < 2 || width <= 0. {
            return;
        }
        let offsets = miters(&points, closed);
        let pixel = self.pixel;
        let (core, fade) = if width >= pixel {
            ((width - pixel) * 0.5, 1.)
        } else {
            (0., width / pixel)
        };
        let reach = core + pixel;
        let first = self.mesh.vertices.len() as u32;
        for (point, offset) in points.iter().zip(&offsets) {
            let color = ink(*point).times(fade);
            self.vertex(*point + *offset * reach, Ink::CLEAR);
            self.vertex(*point + *offset * core, color);
            self.vertex(*point - *offset * core, color);
            self.vertex(*point - *offset * reach, Ink::CLEAR);
        }
        let count = points.len() as u32;
        let segments = if closed { count } else { count - 1 };
        for index in 0..segments {
            let next = (index + 1) % count;
            let (a, b) = (first + 4 * index, first + 4 * next);
            for lane in 0..3 {
                self.mesh.add_triangle(a + lane, b + lane, b + lane + 1);
                self.mesh.add_triangle(a + lane, b + lane + 1, a + lane + 1);
            }
        }
    }
}

/// The ends of the chord that the edge of `plane` cuts through a convex polygon.
pub(super) fn chord(polygon: &[Pos2], plane: HalfPlane) -> Option<(Pos2, Pos2)> {
    let mut cuts = polygon.iter().enumerate().filter_map(|(index, &point)| {
        let next = polygon[(index + 1) % polygon.len()];
        let (here, there) = (plane.distance(point), plane.distance(next));
        ((here < 0.) != (there < 0.)).then(|| point + (next - point) * (here / (here - there)))
    });
    Some((cuts.next()?, cuts.next()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    #[test]
    fn gradient_bands_share_their_cut_vertices() {
        let square = [pos2(0., 0.), pos2(10., 0.), pos2(10., 10.), pos2(0., 10.)];
        let (below, above) = split(&square, |point| point.x, 4.);
        assert!(below.contains(&pos2(4., 0.)) && above.contains(&pos2(4., 0.)));
        assert!(below.contains(&pos2(4., 10.)) && above.contains(&pos2(4., 10.)));
        assert!((signed_area(&below).abs() - 40.).abs() < 1e-3);
        assert!((signed_area(&above).abs() - 60.).abs() < 1e-3);
    }

    #[test]
    fn linear_fill_matches_its_stops_at_every_vertex() {
        let white = Ink::new(Color32::WHITE, 1.);
        let stops = [(0., Ink::CLEAR), (0.5, white), (1., Ink::CLEAR)];
        let fill = Fill::Linear {
            from: pos2(0., 0.),
            to: pos2(10., 0.),
            stops: &stops,
        };
        let mut brush = Brush::new(1.);
        brush.fill(
            &rounded_rect(pos2(5., 5.), vec2(5., 5.), 2., 4),
            &fill,
            None,
        );
        let mesh = brush.finish();
        assert!(
            mesh.vertices
                .iter()
                .any(|vertex| vertex.color == Color32::WHITE)
        );
        for vertex in &mesh.vertices {
            let expected = fill.at(vertex.pos).color();
            let fringe = vertex.color == Color32::TRANSPARENT;
            assert!(fringe || vertex.color == expected);
        }
    }
}
