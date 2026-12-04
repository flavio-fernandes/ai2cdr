//! Adobe Illustrator reader.
//!
//! Modern .ai files (Illustrator 9 and later, saved with "Create PDF Compatible File",
//! which is the default) are PDF files. We read the first page's drawing operators and
//! turn every painted path into a `Shape`, grouped by Illustrator layer (PDF optional
//! content groups).

use std::collections::HashMap;

use anyhow::{Context, Result, anyhow, bail};
use lopdf::content::Content;
use lopdf::{Dictionary, Document, Object, ObjectId};

use crate::model::{Color, Drawing, Layer, Pt, Seg, Shape, Stroke, Subpath};

const DEFAULT_LAYER: &str = "Layer 1";
const MAX_FORM_DEPTH: usize = 16;

type Matrix = [f64; 6];

fn mul(m: &Matrix, n: &Matrix) -> Matrix {
    // m then n (row vector convention, as in PDF: p' = p * m * n)
    [
        m[0] * n[0] + m[1] * n[2],
        m[0] * n[1] + m[1] * n[3],
        m[2] * n[0] + m[3] * n[2],
        m[2] * n[1] + m[3] * n[3],
        m[4] * n[0] + m[5] * n[2] + n[4],
        m[4] * n[1] + m[5] * n[3] + n[5],
    ]
}

fn apply(m: &Matrix, x: f64, y: f64) -> Pt {
    Pt::new(m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

#[derive(Debug, Clone)]
enum ColorSpace {
    Gray,
    Rgb,
    Cmyk,
    /// Separation/DeviceN with an exponential (type 2) tint transform into `alt`
    Tint {
        alt: Box<ColorSpace>,
        c0: Vec<f64>,
        c1: Vec<f64>,
        n: f64,
    },
    /// Separation we cannot evaluate: tint 1 = black
    TintGray,
    Pattern,
}

impl ColorSpace {
    fn initial(&self) -> Color {
        match self {
            ColorSpace::Gray | ColorSpace::Rgb | ColorSpace::Cmyk | ColorSpace::Pattern => {
                Color::Gray(0)
            }
            _ => self.color(&[1.0]),
        }
    }

    fn color(&self, v: &[f64]) -> Color {
        let g = |i: usize| v.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
        let b = |x: f64| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
        match self {
            ColorSpace::Gray => Color::Gray(b(g(0))),
            ColorSpace::Rgb => Color::Rgb(b(g(0)), b(g(1)), b(g(2))),
            ColorSpace::Cmyk => cmyk(g(0), g(1), g(2), g(3)),
            ColorSpace::Tint { alt, c0, c1, n } => {
                let t = g(0).powf(*n);
                let out: Vec<f64> = c0
                    .iter()
                    .zip(c1.iter())
                    .map(|(a, b)| a + t * (b - a))
                    .collect();
                alt.color(&out)
            }
            ColorSpace::TintGray => Color::Gray(b(1.0 - g(0))),
            ColorSpace::Pattern => Color::Gray(0),
        }
    }
}

fn cmyk(c: f64, m: f64, y: f64, k: f64) -> Color {
    let b = |x: f64| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
    if c == 0.0 && m == 0.0 && y == 0.0 {
        return Color::Gray(b(1.0 - k));
    }
    Color::Rgb(
        b((1.0 - c) * (1.0 - k)),
        b((1.0 - m) * (1.0 - k)),
        b((1.0 - y) * (1.0 - k)),
    )
}

#[derive(Debug, Clone)]
struct GState {
    ctm: Matrix,
    fill: Color,
    stroke: Color,
    fill_cs: ColorSpace,
    stroke_cs: ColorSpace,
    line_width: f64,
}

struct Interp<'a> {
    doc: &'a Document,
    gs: GState,
    stack: Vec<GState>,
    /// marked content: Some((layer name, hidden)) for optional-content markers
    mc: Vec<Option<(String, bool)>>,
    subpaths: Vec<Subpath>,
    cur: Option<Subpath>,
    layers: Vec<Layer>,
    layer_index: HashMap<String, usize>,
    hidden_ocgs: Vec<ObjectId>,
    hidden_skipped: HashMap<String, usize>,
    text_blocks: usize,
    images: usize,
    shadings: usize,
    unsupported_colors: usize,
    clip_masks: usize,
    page: [f64; 4],
}

fn num(o: &Object) -> Option<f64> {
    match o {
        Object::Integer(i) => Some(*i as f64),
        Object::Real(r) => Some(*r),
        _ => None,
    }
}

fn nums(ops: &[Object]) -> Vec<f64> {
    ops.iter().filter_map(num).collect()
}

fn deref<'a>(doc: &'a Document, o: &'a Object) -> &'a Object {
    doc.dereference(o).map(|(_, o)| o).unwrap_or(o)
}

fn dict<'a>(doc: &'a Document, o: &'a Object) -> Option<&'a Dictionary> {
    match deref(doc, o) {
        Object::Dictionary(d) => Some(d),
        Object::Stream(s) => Some(&s.dict),
        _ => None,
    }
}

fn get<'a>(doc: &'a Document, d: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    d.get(key).ok().map(|o| deref(doc, o))
}

fn get_dict<'a>(doc: &'a Document, d: &'a Dictionary, key: &[u8]) -> Option<&'a Dictionary> {
    d.get(key).ok().and_then(|o| dict(doc, o))
}

fn name_of(o: &Object) -> Option<&[u8]> {
    match o {
        Object::Name(n) => Some(n.as_slice()),
        _ => None,
    }
}

fn text_of(o: &Object) -> Option<String> {
    match o {
        Object::String(bytes, _) => {
            if bytes.starts_with(&[0xfe, 0xff]) {
                let u: Vec<u16> = bytes[2..]
                    .chunks(2)
                    .map(|c| u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)]))
                    .collect();
                Some(String::from_utf16_lossy(&u))
            } else {
                Some(bytes.iter().map(|&b| b as char).collect())
            }
        }
        Object::Name(n) => Some(String::from_utf8_lossy(n).into_owned()),
        _ => None,
    }
}

/// Look up an inheritable page attribute.
fn page_attr<'a>(doc: &'a Document, page: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    let mut d = page;
    for _ in 0..32 {
        if let Some(o) = get(doc, d, key) {
            return Some(o);
        }
        d = get_dict(doc, d, b"Parent")?;
    }
    None
}

impl<'a> Interp<'a> {
    fn color_space(&self, res: Option<&Dictionary>, o: &Object, depth: usize) -> ColorSpace {
        let o = deref(self.doc, o);
        if depth > 4 {
            return ColorSpace::Gray;
        }
        if let Some(n) = name_of(o) {
            match n {
                b"DeviceGray" | b"G" | b"CalGray" => return ColorSpace::Gray,
                b"DeviceRGB" | b"RGB" | b"CalRGB" => return ColorSpace::Rgb,
                b"DeviceCMYK" | b"CMYK" => return ColorSpace::Cmyk,
                b"Pattern" => return ColorSpace::Pattern,
                _ => {}
            }
            if let Some(cs) = res
                .and_then(|r| get_dict(self.doc, r, b"ColorSpace"))
                .and_then(|d| get(self.doc, d, n))
            {
                return self.color_space(res, cs, depth + 1);
            }
            return ColorSpace::Gray;
        }
        if let Object::Array(a) = o {
            let family = a.first().and_then(name_of).unwrap_or(b"");
            match family {
                b"ICCBased" => {
                    let n = a
                        .get(1)
                        .and_then(|s| dict(self.doc, s))
                        .and_then(|d| get(self.doc, d, b"N"))
                        .and_then(num)
                        .unwrap_or(3.0) as usize;
                    return match n {
                        1 => ColorSpace::Gray,
                        4 => ColorSpace::Cmyk,
                        _ => ColorSpace::Rgb,
                    };
                }
                b"CalGray" => return ColorSpace::Gray,
                b"CalRGB" | b"Lab" => return ColorSpace::Rgb,
                b"Pattern" => return ColorSpace::Pattern,
                b"Separation" | b"DeviceN" => {
                    let alt = a.get(2).map(|o| self.color_space(res, o, depth + 1));
                    let func = a.get(3).and_then(|f| dict(self.doc, f));
                    if let (Some(alt), Some(f)) = (alt, func) {
                        let ftype = get(self.doc, f, b"FunctionType").and_then(num);
                        if ftype == Some(2.0) {
                            let arr = |k: &[u8], d: Vec<f64>| match get(self.doc, f, k) {
                                Some(Object::Array(v)) => v.iter().filter_map(num).collect(),
                                _ => d,
                            };
                            let c0 = arr(b"C0", vec![0.0]);
                            let c1 = arr(b"C1", vec![1.0]);
                            let n = get(self.doc, f, b"N").and_then(num).unwrap_or(1.0);
                            return ColorSpace::Tint {
                                alt: Box::new(alt),
                                c0,
                                c1,
                                n,
                            };
                        }
                    }
                    return ColorSpace::TintGray;
                }
                b"Indexed" | b"I" => {
                    // rare for vector art; treat as gray
                    return ColorSpace::Gray;
                }
                _ => {}
            }
        }
        ColorSpace::Gray
    }

    fn layer_name(&self) -> (String, bool) {
        for (name, hidden) in self.mc.iter().rev().flatten() {
            return (name.clone(), *hidden);
        }
        (DEFAULT_LAYER.to_string(), false)
    }

    fn emit(&mut self, fill: bool, even_odd: bool, stroke: bool) {
        if let Some(sp) = self.cur.take() {
            self.subpaths.push(sp);
        }
        let mut subpaths = std::mem::take(&mut self.subpaths);
        subpaths.retain(|sp| !sp.segs.is_empty());
        if subpaths.is_empty() || (!fill && !stroke) {
            return;
        }
        if fill && !stroke {
            // PDF fills implicitly close every subpath; CorelDRAW only fills closed curves
            for sp in &mut subpaths {
                sp.closed = true;
            }
        }
        let (layer, hidden) = self.layer_name();
        if hidden {
            *self.hidden_skipped.entry(layer).or_default() += 1;
            return;
        }
        let m = &self.gs.ctm;
        let scale = (m[0] * m[3] - m[1] * m[2]).abs().sqrt();
        let shape = Shape {
            subpaths,
            fill: fill.then_some(self.gs.fill),
            even_odd,
            stroke: stroke.then_some(Stroke {
                color: self.gs.stroke,
                width: self.gs.line_width * scale,
            }),
        };
        let idx = match self.layer_index.get(&layer) {
            Some(&i) => i,
            None => {
                self.layers.push(Layer {
                    name: layer.clone(),
                    shapes: Vec::new(),
                });
                self.layer_index.insert(layer, self.layers.len() - 1);
                self.layers.len() - 1
            }
        };
        self.layers[idx].shapes.push(shape);
    }

    fn close(&mut self) {
        if let Some(mut sp) = self.cur.take() {
            sp.closed = true;
            let start = sp.start;
            self.subpaths.push(sp);
            // after h the current point is the subpath start; a following l/c starts a new subpath there
            self.cur = Some(Subpath {
                start,
                segs: Vec::new(),
                closed: false,
            });
        }
    }

    fn clip_is_page(&self) -> bool {
        let mut sps: Vec<&Subpath> = self.subpaths.iter().collect();
        if let Some(c) = self.cur.as_ref().filter(|c| !c.segs.is_empty()) {
            sps.push(c);
        }
        let Some(b) = crate::model::bounds(&sps.into_iter().cloned().collect::<Vec<_>>()) else {
            return true;
        };
        let p = self.page;
        let tol = 1.0;
        b[0] <= p[0] + tol && b[1] <= p[1] + tol && b[2] >= p[2] - tol && b[3] >= p[3] - tol
    }

    fn current_point(&self) -> Option<Pt> {
        self.cur
            .as_ref()
            .map(|sp| sp.segs.last().map(|s| s.end()).unwrap_or(sp.start))
    }

    fn push_seg(&mut self, seg: Seg) {
        if let Some(sp) = self.cur.as_mut() {
            sp.segs.push(seg);
        }
    }

    fn move_to(&mut self, p: Pt) {
        if let Some(sp) = self.cur.take()
            && !sp.segs.is_empty()
        {
            self.subpaths.push(sp);
        }
        self.cur = Some(Subpath {
            start: p,
            segs: Vec::new(),
            closed: false,
        });
    }

    fn run(&mut self, content: &[u8], res: Option<&'a Dictionary>, depth: usize) -> Result<()> {
        let content =
            Content::decode(content).map_err(|e| anyhow!("cannot read drawing operators: {e}"))?;
        for op in &content.operations {
            let o = &op.operands;
            let v = nums(o);
            let m = self.gs.ctm;
            match op.operator.as_str() {
                "q" => self.stack.push(self.gs.clone()),
                "Q" => {
                    if let Some(g) = self.stack.pop() {
                        self.gs = g;
                    }
                }
                "cm" if v.len() == 6 => {
                    let n = [v[0], v[1], v[2], v[3], v[4], v[5]];
                    self.gs.ctm = mul(&n, &self.gs.ctm);
                }
                "w" if !v.is_empty() => self.gs.line_width = v[0],
                "gs" => {
                    if let Some(lw) = o
                        .first()
                        .and_then(name_of)
                        .and_then(|n| {
                            res.and_then(|r| get_dict(self.doc, r, b"ExtGState"))
                                .and_then(|d| get_dict(self.doc, d, n))
                        })
                        .and_then(|g| get(self.doc, g, b"LW"))
                        .and_then(num)
                    {
                        self.gs.line_width = lw;
                    }
                }
                // path construction
                "m" if v.len() >= 2 => self.move_to(apply(&m, v[0], v[1])),
                "l" if v.len() >= 2 => {
                    if self.cur.is_none() {
                        self.move_to(apply(&m, v[0], v[1]));
                    } else {
                        self.push_seg(Seg::Line(apply(&m, v[0], v[1])));
                    }
                }
                "c" if v.len() >= 6 => self.push_seg(Seg::Cubic(
                    apply(&m, v[0], v[1]),
                    apply(&m, v[2], v[3]),
                    apply(&m, v[4], v[5]),
                )),
                "v" if v.len() >= 4 => {
                    if let Some(cp) = self.current_point() {
                        self.push_seg(Seg::Cubic(cp, apply(&m, v[0], v[1]), apply(&m, v[2], v[3])));
                    }
                }
                "y" if v.len() >= 4 => {
                    let p = apply(&m, v[2], v[3]);
                    self.push_seg(Seg::Cubic(apply(&m, v[0], v[1]), p, p));
                }
                "h" => self.close(),
                "re" if v.len() >= 4 => {
                    let (x, y, w, h) = (v[0], v[1], v[2], v[3]);
                    self.move_to(apply(&m, x, y));
                    self.push_seg(Seg::Line(apply(&m, x + w, y)));
                    self.push_seg(Seg::Line(apply(&m, x + w, y + h)));
                    self.push_seg(Seg::Line(apply(&m, x, y + h)));
                    self.close();
                }
                // painting
                "f" | "F" => self.emit(true, false, false),
                "f*" => self.emit(true, true, false),
                "S" => self.emit(false, false, true),
                "s" => {
                    self.close();
                    self.emit(false, false, true)
                }
                "B" => self.emit(true, false, true),
                "B*" => self.emit(true, true, true),
                "b" => {
                    self.close();
                    self.emit(true, false, true)
                }
                "b*" => {
                    self.close();
                    self.emit(true, true, true)
                }
                "n" => {
                    self.subpaths.clear();
                    self.cur = None;
                }
                "W" | "W*" => {
                    // clipping is not converted; a clip that is just the artboard is harmless
                    if !self.clip_is_page() {
                        self.clip_masks += 1;
                    }
                }
                // color
                "g" => {
                    self.gs.fill_cs = ColorSpace::Gray;
                    self.gs.fill = ColorSpace::Gray.color(&v)
                }
                "G" => {
                    self.gs.stroke_cs = ColorSpace::Gray;
                    self.gs.stroke = ColorSpace::Gray.color(&v)
                }
                "rg" => {
                    self.gs.fill_cs = ColorSpace::Rgb;
                    self.gs.fill = ColorSpace::Rgb.color(&v)
                }
                "RG" => {
                    self.gs.stroke_cs = ColorSpace::Rgb;
                    self.gs.stroke = ColorSpace::Rgb.color(&v)
                }
                "k" => {
                    self.gs.fill_cs = ColorSpace::Cmyk;
                    self.gs.fill = ColorSpace::Cmyk.color(&v)
                }
                "K" => {
                    self.gs.stroke_cs = ColorSpace::Cmyk;
                    self.gs.stroke = ColorSpace::Cmyk.color(&v)
                }
                "cs" | "CS" => {
                    if let Some(cs) = o.first() {
                        let cs = self.color_space(res, cs, 0);
                        let c = cs.initial();
                        if op.operator == "cs" {
                            self.gs.fill_cs = cs;
                            self.gs.fill = c;
                        } else {
                            self.gs.stroke_cs = cs;
                            self.gs.stroke = c;
                        }
                    }
                }
                "sc" | "scn" => {
                    if matches!(self.gs.fill_cs, ColorSpace::Pattern) || v.is_empty() {
                        self.unsupported_colors += 1;
                    } else {
                        self.gs.fill = self.gs.fill_cs.color(&v);
                    }
                }
                "SC" | "SCN" => {
                    if matches!(self.gs.stroke_cs, ColorSpace::Pattern) || v.is_empty() {
                        self.unsupported_colors += 1;
                    } else {
                        self.gs.stroke = self.gs.stroke_cs.color(&v);
                    }
                }
                // layers (optional content)
                "BDC" => {
                    let mut entry = None;
                    if o.first().and_then(name_of) == Some(b"OC")
                        && let Some(prop) = o.get(1)
                    {
                        let (id, ocg) = match prop {
                            Object::Name(n) => {
                                let r = res
                                    .and_then(|r| get_dict(self.doc, r, b"Properties"))
                                    .and_then(|p| p.get(n).ok());
                                match r {
                                    Some(Object::Reference(id)) => {
                                        (Some(*id), self.doc.get_dictionary(*id).ok())
                                    }
                                    Some(other) => (None, dict(self.doc, other)),
                                    None => (None, None),
                                }
                            }
                            other => (None, dict(self.doc, other)),
                        };
                        if let Some(ocg) = ocg {
                            let name = get(self.doc, ocg, b"Name")
                                .and_then(text_of)
                                .unwrap_or_else(|| DEFAULT_LAYER.to_string());
                            let hidden = id.is_some_and(|id| self.hidden_ocgs.contains(&id));
                            entry = Some((name, hidden));
                        }
                    }
                    self.mc.push(entry);
                }
                "BMC" => self.mc.push(None),
                "EMC" => {
                    self.mc.pop();
                }
                // things we do not convert
                "BT" => self.text_blocks += 1,
                "sh" => self.shadings += 1,
                "BI" | "ID" | "EI" => self.images += 1,
                "Do" => {
                    let Some(n) = o.first().and_then(name_of) else {
                        continue;
                    };
                    let Some(xo) = res
                        .and_then(|r| get_dict(self.doc, r, b"XObject"))
                        .and_then(|x| x.get(n).ok())
                        .map(|x| deref(self.doc, x))
                    else {
                        continue;
                    };
                    let Object::Stream(stream) = xo else { continue };
                    match get(self.doc, &stream.dict, b"Subtype").and_then(name_of) {
                        Some(b"Form") if depth < MAX_FORM_DEPTH => {
                            let data = stream
                                .decompressed_content()
                                .unwrap_or_else(|_| stream.content.clone());
                            let form_res = get_dict(self.doc, &stream.dict, b"Resources").or(res);
                            let saved = self.gs.clone();
                            let saved_depth = self.stack.len();
                            if let Some(Object::Array(a)) = get(self.doc, &stream.dict, b"Matrix") {
                                let f: Vec<f64> = a.iter().filter_map(num).collect();
                                if f.len() == 6 {
                                    self.gs.ctm =
                                        mul(&[f[0], f[1], f[2], f[3], f[4], f[5]], &self.gs.ctm);
                                }
                            }
                            let mc_depth = self.mc.len();
                            self.run(&data, form_res, depth + 1)?;
                            self.stack.truncate(saved_depth);
                            self.mc.truncate(mc_depth);
                            self.gs = saved;
                        }
                        Some(b"Image") => self.images += 1,
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// Read an Adobe Illustrator file into a `Drawing`.
pub fn read_ai(bytes: &[u8]) -> Result<Drawing> {
    let head = &bytes[..bytes.len().min(1024)];
    if !head.windows(5).any(|w| w == b"%PDF-") {
        bail!(
            "This .ai file is not PDF compatible (it may be an old Illustrator 8 or EPS file). \
             In Illustrator, use File > Save As > Adobe Illustrator and keep \
             \"Create PDF Compatible File\" checked, then try again."
        );
    }
    let doc = Document::load_mem(bytes)
        .context("cannot open the Illustrator file (is it password protected?)")?;
    let pages = doc.get_pages();
    let (&_, &page_id) = pages
        .iter()
        .next()
        .ok_or_else(|| anyhow!("the file has no artboards"))?;
    let page = doc
        .get_dictionary(page_id)
        .context("cannot read the first artboard")?;

    let bx = page_attr(&doc, page, b"CropBox")
        .or_else(|| page_attr(&doc, page, b"MediaBox"))
        .and_then(|o| match o {
            Object::Array(a) => Some(a.iter().filter_map(num).collect::<Vec<_>>()),
            _ => None,
        })
        .filter(|v| v.len() == 4)
        .unwrap_or_else(|| vec![0.0, 0.0, 612.0, 792.0]);
    let (x0, y0) = (bx[0].min(bx[2]), bx[1].min(bx[3]));
    let (width, height) = ((bx[2] - bx[0]).abs(), (bx[3] - bx[1]).abs());

    let mut hidden_ocgs = Vec::new();
    if let Ok(catalog) = doc.catalog()
        && let Some(ocp) = get_dict(&doc, catalog, b"OCProperties")
        && let Some(d) = get_dict(&doc, ocp, b"D")
        && let Some(Object::Array(off)) = get(&doc, d, b"OFF")
    {
        hidden_ocgs.extend(off.iter().filter_map(|o| o.as_reference().ok()));
    }

    let res = page_attr(&doc, page, b"Resources").and_then(|o| dict(&doc, o));
    let content = doc.get_page_content(page_id);
    if content.is_empty() {
        bail!("cannot read the artboard contents");
    }

    let initial = GState {
        // shift so the artboard's lower-left corner is the origin
        ctm: [1.0, 0.0, 0.0, 1.0, -x0, -y0],
        fill: Color::Gray(0),
        stroke: Color::Gray(0),
        fill_cs: ColorSpace::Gray,
        stroke_cs: ColorSpace::Gray,
        line_width: 1.0,
    };
    let mut it = Interp {
        doc: &doc,
        gs: initial,
        stack: Vec::new(),
        mc: Vec::new(),
        subpaths: Vec::new(),
        cur: None,
        layers: Vec::new(),
        layer_index: HashMap::new(),
        hidden_ocgs,
        hidden_skipped: HashMap::new(),
        text_blocks: 0,
        images: 0,
        shadings: 0,
        unsupported_colors: 0,
        clip_masks: 0,
        page: [0.0, 0.0, width, height],
    };
    it.run(&content, res, 0)?;

    let mut warnings = Vec::new();
    if pages.len() > 1 {
        warnings.push(format!(
            "The file has {} artboards; only the first one was converted.",
            pages.len()
        ));
    }
    if it.text_blocks > 0 {
        warnings.push(format!(
            "{} text block(s) were skipped. In Illustrator, select the text and use \
             Type > Create Outlines, then save and convert again.",
            it.text_blocks
        ));
    }
    if it.images > 0 {
        warnings.push(format!(
            "{} image(s) were skipped (only vector paths are converted).",
            it.images
        ));
    }
    if it.shadings > 0 {
        warnings.push(format!("{} gradient fill(s) were skipped.", it.shadings));
    }
    if it.unsupported_colors > 0 {
        warnings.push(format!(
            "{} pattern or gradient color(s) were replaced with black.",
            it.unsupported_colors
        ));
    }
    if it.clip_masks > 0 {
        warnings.push(format!(
            "{} clipping mask(s) found: the hidden parts of clipped artwork will show (and be cut). \
             In Illustrator, use Object > Clipping Mask > Release, or Pathfinder > Crop, before converting.",
            it.clip_masks
        ));
    }
    let mut hidden: Vec<_> = it.hidden_skipped.into_iter().collect();
    hidden.sort();
    for (name, n) in hidden {
        warnings.push(format!(
            "Hidden layer \"{name}\" was skipped ({n} shape(s))."
        ));
    }

    let drawing = Drawing {
        width,
        height,
        layers: it.layers,
        warnings,
    };
    if drawing.shape_count() == 0 {
        bail!("No vector shapes were found in this file.");
    }
    Ok(drawing)
}
