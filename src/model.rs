//! Format-neutral vector drawing model shared by the AI reader and the CDR writer.
//!
//! Coordinates are PDF points (1/72 in), origin bottom-left, y up.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pt {
    pub x: f64,
    pub y: f64,
}

impl Pt {
    pub fn new(x: f64, y: f64) -> Self {
        Pt { x, y }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Seg {
    Line(Pt),
    Cubic(Pt, Pt, Pt),
}

impl Seg {
    pub fn end(&self) -> Pt {
        match *self {
            Seg::Line(p) => p,
            Seg::Cubic(_, _, p) => p,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Subpath {
    pub start: Pt,
    pub segs: Vec<Seg>,
    pub closed: bool,
}

/// Colors as the laser software will see them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Color {
    /// 0 = black, 255 = white
    Gray(u8),
    Rgb(u8, u8, u8),
}

impl Color {
    pub fn to_rgb(self) -> (u8, u8, u8) {
        match self {
            Color::Gray(g) => (g, g, g),
            Color::Rgb(r, g, b) => (r, g, b),
        }
    }

    pub fn hex(self) -> String {
        let (r, g, b) = self.to_rgb();
        format!("#{r:02x}{g:02x}{b:02x}")
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stroke {
    pub color: Color,
    /// width in points
    pub width: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub subpaths: Vec<Subpath>,
    pub fill: Option<Color>,
    pub even_odd: bool,
    pub stroke: Option<Stroke>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    pub name: String,
    /// bottom-most first (PDF painting order)
    pub shapes: Vec<Shape>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Drawing {
    /// page (artboard) size in points
    pub width: f64,
    pub height: f64,
    /// bottom-most first
    pub layers: Vec<Layer>,
    /// things that could not be converted, for the user
    pub warnings: Vec<String>,
}

impl Drawing {
    pub fn shape_count(&self) -> usize {
        self.layers.iter().map(|l| l.shapes.len()).sum()
    }
}

/// Tight bounding box of a cubic segment (x0,y0,x1,y1).
pub fn cubic_bounds(p0: Pt, c1: Pt, c2: Pt, p3: Pt, bb: &mut [f64; 4]) {
    fn extend(bb: &mut [f64; 4], p: Pt) {
        bb[0] = bb[0].min(p.x);
        bb[1] = bb[1].min(p.y);
        bb[2] = bb[2].max(p.x);
        bb[3] = bb[3].max(p.y);
    }
    extend(bb, p0);
    extend(bb, p3);
    for axis in 0..2 {
        let (a0, a1, a2, a3) = if axis == 0 {
            (p0.x, c1.x, c2.x, p3.x)
        } else {
            (p0.y, c1.y, c2.y, p3.y)
        };
        // derivative coefficients: a t^2 + b t + c
        let a = -a0 + 3.0 * a1 - 3.0 * a2 + a3;
        let b = 2.0 * (a0 - 2.0 * a1 + a2);
        let c = a1 - a0;
        let mut roots = [f64::NAN; 2];
        if a.abs() < 1e-12 {
            if b.abs() > 1e-12 {
                roots[0] = -c / b;
            }
        } else {
            let disc = b * b - 4.0 * a * c;
            if disc >= 0.0 {
                let s = disc.sqrt();
                roots[0] = (-b + s) / (2.0 * a);
                roots[1] = (-b - s) / (2.0 * a);
            }
        }
        for t in roots {
            if t > 0.0 && t < 1.0 {
                let mt = 1.0 - t;
                let x = mt * mt * mt * p0.x
                    + 3.0 * mt * mt * t * c1.x
                    + 3.0 * mt * t * t * c2.x
                    + t * t * t * p3.x;
                let y = mt * mt * mt * p0.y
                    + 3.0 * mt * mt * t * c1.y
                    + 3.0 * mt * t * t * c2.y
                    + t * t * t * p3.y;
                extend(bb, Pt::new(x, y));
            }
        }
    }
}

/// Tight bounds of a list of subpaths, or None if empty.
pub fn bounds(subpaths: &[Subpath]) -> Option<[f64; 4]> {
    let mut bb = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    let mut any = false;
    for sp in subpaths {
        let mut cur = sp.start;
        cubic_bounds(cur, cur, cur, cur, &mut bb);
        any = true;
        for s in &sp.segs {
            match *s {
                Seg::Line(p) => cubic_bounds(cur, cur, p, p, &mut bb),
                Seg::Cubic(c1, c2, p) => cubic_bounds(cur, c1, c2, p, &mut bb),
            }
            cur = s.end();
        }
    }
    any.then_some(bb)
}
