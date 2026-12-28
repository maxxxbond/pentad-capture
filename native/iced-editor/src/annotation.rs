//! Public non-destructive annotation model. All geometry is in original image pixels.
use crate::document::PixelRect;

pub type LayerId = u64;
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AnnotationKind {
    Brush,
    Highlight,
    Line,
    Arrow,
    Rectangle,
    Ellipse,
    Text,
    Step,
    Blur,
    Spotlight,
    Redact,
}
impl AnnotationKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Brush => "Brush",
            Self::Highlight => "Highlight",
            Self::Line => "Line",
            Self::Arrow => "Arrow",
            Self::Rectangle => "Rectangle",
            Self::Ellipse => "Ellipse",
            Self::Text => "Text",
            Self::Step => "Step",
            Self::Blur => "Pixelate",
            Self::Spotlight => "Spotlight",
            Self::Redact => "Redaction",
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cap {
    None,
    Arrow,
    Dot,
    Bar,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    pub color: [u8; 4],
    pub stroke: f32,
    pub font_size: f32,
    pub block: u32,
    pub start: Cap,
    pub end: Cap,
    pub dashed: bool,
}
impl Default for Style {
    fn default() -> Self {
        Self {
            color: [228, 93, 99, 255],
            stroke: 4.,
            font_size: 24.,
            block: 12,
            start: Cap::None,
            end: Cap::None,
            dashed: false,
        }
    }
}
impl Style {
    pub(crate) fn valid(self) -> bool {
        self.stroke.is_finite()
            && (1.0..=100.0).contains(&self.stroke)
            && self.font_size.is_finite()
            && (6.0..=256.0).contains(&self.font_size)
            && (2..=128).contains(&self.block)
    }
}
#[derive(Debug, Clone, PartialEq)]
pub enum Geometry {
    Box(PixelRect),
    Path(Vec<(f32, f32)>),
    Text { position: (f32, f32), value: String },
    Step { position: (f32, f32), number: u32 },
}
impl Geometry {
    pub(crate) fn valid(&self, kind: AnnotationKind) -> bool {
        let point = |&(x, y): &(f32, f32)| {
            x.is_finite() && y.is_finite() && x.abs() <= 65536. && y.abs() <= 65536.
        };
        match (kind, self) {
            (AnnotationKind::Brush, Self::Path(p)) => {
                !p.is_empty() && p.len() <= 100_000 && p.iter().all(point)
            }
            (AnnotationKind::Line | AnnotationKind::Arrow, Self::Path(p)) => {
                (2..=18).contains(&p.len())
                    && p.iter().all(point)
                    && p.windows(2).any(|p| p[0] != p[1])
            }
            (AnnotationKind::Text, Self::Text { position, value }) => {
                point(position)
                    && !value.trim().is_empty()
                    && value.chars().count() <= 4096
                    && !value.contains('\0')
            }
            (AnnotationKind::Step, Self::Step { position, number }) => {
                point(position) && *number <= 999
            }
            (
                AnnotationKind::Highlight
                | AnnotationKind::Rectangle
                | AnnotationKind::Ellipse
                | AnnotationKind::Blur
                | AnnotationKind::Spotlight
                | AnnotationKind::Redact,
                Self::Box(r),
            ) => {
                r.width > 0
                    && r.height > 0
                    && r.x <= 65536
                    && r.y <= 65536
                    && r.width <= 65536
                    && r.height <= 65536
            }
            _ => false,
        }
    }
}
#[derive(Clone, PartialEq)]
pub struct Layer {
    pub id: LayerId,
    pub kind: AnnotationKind,
    pub name: String,
    pub visible: bool,
    pub locked: bool,
    pub style: Style,
    pub geometry: Geometry,
}
impl std::fmt::Debug for Layer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Layer")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("visible", &self.visible)
            .field("locked", &self.locked)
            .finish_non_exhaustive()
    }
}
impl Layer {
    pub fn label(&self) -> &str {
        if !self.name.is_empty() {
            &self.name
        } else if let Geometry::Text { value, .. } = &self.geometry {
            value.lines().next().unwrap_or("Text")
        } else {
            self.kind.label()
        }
    }
    pub fn bounds(&self) -> (f32, f32, f32, f32) {
        match &self.geometry {
            Geometry::Box(r) => (r.x as f32, r.y as f32, r.width as f32, r.height as f32),
            Geometry::Path(points) => {
                let mut l = f32::INFINITY;
                let mut r = f32::NEG_INFINITY;
                let mut t = l;
                let mut b = r;
                for &(x, y) in points {
                    l = l.min(x);
                    r = r.max(x);
                    t = t.min(y);
                    b = b.max(y);
                }
                (l, t, r - l, b - t)
            }
            Geometry::Text {
                position: (x, y),
                value,
            } => (
                *x,
                *y,
                value.lines().map(|l| l.chars().count()).max().unwrap_or(1) as f32
                    * self.style.font_size
                    * 0.72,
                value.lines().count().max(1) as f32 * self.style.font_size * 1.25,
            ),
            Geometry::Step {
                position: (x, y), ..
            } => {
                let s = self.style.font_size.max(12.);
                (*x - s / 2., *y - s / 2., s, s)
            }
        }
    }
    pub fn hit(&self, p: (f32, f32)) -> bool {
        let margin = self.style.stroke / 2. + 2.;
        let (x, y, w, h) = self.bounds();
        match &self.geometry {
            Geometry::Path(points) => {
                fn dist(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
                    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                    let k = (dx * dx + dy * dy).max(f32::EPSILON);
                    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / k).clamp(0., 1.);
                    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
                }
                points.windows(2).any(|v| dist(p, v[0], v[1]) <= margin)
                    || points.first().is_some_and(|&a| dist(p, a, a) <= margin)
            }
            Geometry::Box(_) if self.kind == AnnotationKind::Ellipse => {
                let nx = (p.0 - x - w / 2.) / (w / 2.).max(0.5);
                let ny = (p.1 - y - h / 2.) / (h / 2.).max(0.5);
                (nx.hypot(ny) - 1.).abs() * w.min(h) / 2. <= margin
            }
            Geometry::Box(_) if self.kind == AnnotationKind::Rectangle => {
                let outer = p.0 >= x - margin
                    && p.0 <= x + w + margin
                    && p.1 >= y - margin
                    && p.1 <= y + h + margin;
                let inner = p.0 > x + margin
                    && p.0 < x + w - margin
                    && p.1 > y + margin
                    && p.1 < y + h - margin;
                outer && !inner
            }
            _ => {
                p.0 >= x - margin
                    && p.0 <= x + w + margin
                    && p.1 >= y - margin
                    && p.1 <= y + h + margin
            }
        }
    }
}
