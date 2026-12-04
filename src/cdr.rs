//! CorelDRAW writer.
//!
//! Writes the CorelDRAW X6 (version 16) file format, which CorelDRAW X6 through
//! 2025 open. The file is a zip archive:
//!
//! * `content/root.dat`: a RIFF tree (`CDRG`) describing the document. In this
//!   version almost every chunk is a 16-byte reference (stream number, length,
//!   offset) into one of the data files below.
//! * `content/data/data1.dat`: document data (page setup, fill and outline styles)
//! * `content/data/masterPage.dat`: master page (guides, desktop, grid layers)
//! * `content/data/page1.dat`: the page, its layers and every curve
//! * styles, color profiles, metadata and thumbnails.
//!
//! Records whose meaning is not fully known (page preferences, master page, layer
//! settings, identity transforms) are copied from a file saved by CorelDRAW itself;
//! only the parts we understand (geometry, colors, outline widths, names, sizes)
//! are generated.

use std::collections::HashMap;
use std::io::{Cursor, Write};

use anyhow::Result;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::model::{Color, Drawing, Seg, Shape, Subpath, bounds};
use crate::svg::xml_escape;

/// CorelDRAW units per inch (coordinates are in 1/254000 in, i.e. 0.1 micron)
const UNITS_PER_INCH: f64 = 254000.0;
const UNITS_PER_PT: f64 = UNITS_PER_INCH / 72.0;
/// CorelDRAW "hairline" outline, used when the Illustrator stroke has zero width
const HAIRLINE: i32 = 762;

mod tpl {
    pub const MCFG: &[u8] = include_bytes!("../assets/template/mcfg.bin");
    pub const PREF: &[u8] = include_bytes!("../assets/template/pref.bin");
    pub const FILD_NONE: &[u8] = include_bytes!("../assets/template/fild_none.bin");
    pub const FILD_SOLID: &[u8] = include_bytes!("../assets/template/fild_solid.bin");
    pub const OUTL_NONE: &[u8] = include_bytes!("../assets/template/outl_none.bin");
    pub const OUTL_SOLID: &[u8] = include_bytes!("../assets/template/outl_solid.bin");
    pub const MASTER_PAGE: &[u8] = include_bytes!("../assets/template/master_page.dat");
    pub const LAYER_GUIDES_REF: &[u8] = include_bytes!("../assets/template/layer_guides_ref.bin");
    pub const LAYER_DESKTOP_REF: &[u8] = include_bytes!("../assets/template/layer_desktop_ref.bin");
    pub const LAYER_PAGE_GUIDES: &[u8] = include_bytes!("../assets/template/layer_page_guides.bin");
    pub const LAYER_USER: &[u8] = include_bytes!("../assets/template/layer_user.bin");
    pub const LAYER_GRID_REF: &[u8] = include_bytes!("../assets/template/layer_grid_ref.bin");
    pub const FTIL_IDENTITY: &[u8] = include_bytes!("../assets/template/ftil_identity.bin");
    pub const TRFD_IDENTITY: &[u8] = include_bytes!("../assets/template/trfd_identity.bin");
    pub const DOCUMENT_CDSS: &[u8] = include_bytes!("../assets/template/document.cdss");
    pub const COLOR_XML: &[u8] = include_bytes!("../assets/template/color.xml");
    pub const DOC_PALETTE: &[u8] = include_bytes!("../assets/template/docPalette.xml");
    pub const LINKS_XML: &[u8] = include_bytes!("../assets/template/links.xml");
    pub const SRGB_ICM: &[u8] = include_bytes!("../assets/template/srgb.icm");
    pub const DOTGAIN_ICC: &[u8] = include_bytes!("../assets/template/dotgain20.icc");
}

// byte offsets inside the template records
const MCFG_PAGE_W: usize = 12;
const MCFG_PAGE_H: usize = 16;
const MCFG_PAGE_X0: usize = 670;
const MCFG_PAGE_Y0: usize = 674;
const FILD_ID: usize = 0;
const FILD_GUID: usize = 12;
const FILD_SOLID_COLOR: usize = 0x33;
const OUTL_ID: usize = 0;
const OUTL_GUID: usize = 12;
const OUTL_COLOR_A: usize = 0x35;
const OUTL_TYPE: usize = 0x63;
const OUTL_WIDTH: usize = 0x69;
const OUTL_COLOR_B: usize = 0xa3;
const LAYER_PAGE_GUIDES_GUID: usize = 56;
const LAYER_USER_COLOR: std::ops::Range<usize> = 64..107;

// argument types inside loda records
const ARG_COORDS: u32 = 0x1e;
const ARG_FILL: u32 = 0x14;
const ARG_OUTLINE: u32 = 0x0a;
const ARG_STYLE: u32 = 0xc9;
const ARG_TRANSFORM: u32 = 0x64;
const ARG_36B1: u32 = 0x36b1;
const ARG_NAME: u32 = 0x3e8;
const ARG_LAYER_COLOR: u32 = 0x7d0;
const ARG_GUID: u32 = 0x9c72;
const CHUNK_CURVE: u32 = 3;
const CHUNK_LAYER: u32 = 0;

const STREAM_DOC: u32 = 0;
const STREAM_MASTER: u32 = 1;
const STREAM_PAGE: u32 = 2;

/// Small deterministic random generator for GUIDs (splitmix64).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn guid(&mut self) -> [u8; 16] {
        let mut g = [0u8; 16];
        g[..8].copy_from_slice(&self.next().to_le_bytes());
        g[8..].copy_from_slice(&self.next().to_le_bytes());
        g[7] = (g[7] & 0x0f) | 0x40; // version 4
        g[8] = (g[8] & 0x3f) | 0x80; // variant
        g
    }
}

fn guid_string(g: &[u8; 16]) -> String {
    let d1 = u32::from_le_bytes([g[0], g[1], g[2], g[3]]);
    let d2 = u16::from_le_bytes([g[4], g[5]]);
    let d3 = u16::from_le_bytes([g[6], g[7]]);
    format!(
        "{d1:08x}-{d2:04x}-{d3:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        g[8], g[9], g[10], g[11], g[12], g[13], g[14], g[15]
    )
}

/// FNV-1a, used for deterministic seeds and style GUIDs
fn fnv(data: &[u8], seed: u64) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64 ^ seed;
    for b in data {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn put_u32(buf: &mut [u8], at: usize, v: u32) {
    buf[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn put_i32(buf: &mut [u8], at: usize, v: i32) {
    buf[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

/// The 12-byte color as CorelDRAW stores it: model, palette, 4 reserved bytes, value.
fn color_bytes(c: Color) -> [u8; 12] {
    let mut b = [0u8; 12];
    match c {
        Color::Gray(g) => {
            b[0] = 9; // GRAY255
            b[8] = g;
        }
        Color::Rgb(r, g, bl) => {
            b[0] = 5; // RGB255
            b[8] = bl;
            b[9] = g;
            b[10] = r;
        }
    }
    b[2] = 5; // USER palette
    b
}

fn color_string(c: Color) -> String {
    const NO_PALETTE: &str = "00000000-0000-0000-0000-000000000000";
    match c {
        Color::Gray(g) => format!("GRAY255,USER,{g},100,{NO_PALETTE}"),
        Color::Rgb(r, g, b) => format!("RGB255,USER,{r},{g},{b},100,{NO_PALETTE}"),
    }
}

fn utf16z(s: &str) -> Vec<u8> {
    let mut v: Vec<u8> = s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    v.extend_from_slice(&[0, 0]);
    v
}

/// Build an argument record (loda): header, argument offsets, argument types, data.
fn build_args(chunk_type: u32, args: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let n = args.len();
    let start_offsets = 20usize;
    let start_types = start_offsets + 4 * (n + 1);
    let data_start = start_types + 4 * n;
    let total = data_start + args.iter().map(|(_, d)| d.len()).sum::<usize>();
    let mut out = Vec::with_capacity(total);
    for v in [total, n, start_offsets, start_types] {
        out.extend_from_slice(&(v as u32).to_le_bytes());
    }
    out.extend_from_slice(&chunk_type.to_le_bytes());
    let mut off = data_start;
    for (_, d) in args {
        out.extend_from_slice(&(off as u32).to_le_bytes());
        off += d.len();
    }
    out.extend_from_slice(&(total as u32).to_le_bytes());
    for (t, _) in args.iter().rev() {
        out.extend_from_slice(&t.to_le_bytes());
    }
    for (_, d) in args {
        out.extend_from_slice(d);
    }
    out
}

/// RIFF tree node; chunk payloads are always 16 bytes in this format version.
enum Node {
    Chunk(&'static [u8; 4], [u8; 16]),
    List(&'static [u8; 4], Vec<Node>),
}

impl Node {
    fn write(&self, out: &mut Vec<u8>) {
        match self {
            Node::Chunk(id, data) => {
                out.extend_from_slice(*id);
                out.extend_from_slice(&16u32.to_le_bytes());
                out.extend_from_slice(data);
            }
            Node::List(kind, children) => {
                out.extend_from_slice(b"LIST");
                let size_at = out.len();
                out.extend_from_slice(&[0; 4]);
                out.extend_from_slice(*kind);
                for c in children {
                    c.write(out);
                }
                let size = (out.len() - size_at - 4) as u32;
                out[size_at..size_at + 4].copy_from_slice(&size.to_le_bytes());
            }
        }
    }
}

/// Chunk whose (up to 8 bytes of) data lives inside the 16-byte reference itself.
fn inline(id: &'static [u8; 4], data: &[u8]) -> Node {
    let mut r = [0u8; 16];
    r[..4].copy_from_slice(&u32::MAX.to_le_bytes());
    r[4..8].copy_from_slice(&(data.len() as u32).to_le_bytes());
    r[8..8 + data.len()].copy_from_slice(data);
    Node::Chunk(id, r)
}

fn reference(id: &'static [u8; 4], stream: u32, len: usize, off: usize) -> Node {
    let mut r = [0u8; 16];
    r[..4].copy_from_slice(&stream.to_le_bytes());
    r[4..8].copy_from_slice(&(len as u32).to_le_bytes());
    r[8..12].copy_from_slice(&(off as u32).to_le_bytes());
    Node::Chunk(id, r)
}

/// A data file that chunks point into.
struct Stream {
    num: u32,
    data: Vec<u8>,
}

impl Stream {
    fn add(&mut self, id: &'static [u8; 4], bytes: &[u8]) -> Node {
        let off = self.data.len();
        self.data.extend_from_slice(bytes);
        reference(id, self.num, bytes.len(), off)
    }
}

/// Bounding box in CDR units: [xmin, ymax, xmax, ymin] (the order CorelDRAW stores).
fn bbox_bytes(b: [i32; 4]) -> Vec<u8> {
    b.iter().flat_map(|v| v.to_le_bytes()).collect()
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct OutlineKey {
    color: Color,
    width: i32,
}

struct Styles {
    fills: Vec<Color>,
    fill_ids: HashMap<Color, u32>,
    outlines: Vec<OutlineKey>,
    outline_ids: HashMap<OutlineKey, u32>,
}

/// Fill id 1 and outline id 1 are "none".
impl Styles {
    fn new() -> Self {
        Styles {
            fills: Vec::new(),
            fill_ids: HashMap::new(),
            outlines: Vec::new(),
            outline_ids: HashMap::new(),
        }
    }

    fn fill_id(&mut self, c: Option<Color>) -> u32 {
        let Some(c) = c else { return 1 };
        if let Some(&id) = self.fill_ids.get(&c) {
            return id;
        }
        self.fills.push(c);
        let id = self.fills.len() as u32 + 1;
        self.fill_ids.insert(c, id);
        id
    }

    fn outline_id(&mut self, k: Option<OutlineKey>) -> u32 {
        let Some(k) = k else { return 1 };
        if let Some(&id) = self.outline_ids.get(&k) {
            return id;
        }
        self.outlines.push(k);
        let id = self.outlines.len() as u32 + 1;
        self.outline_ids.insert(k, id);
        id
    }
}

fn style_json(fill: Option<Color>, even_odd: bool, outline: Option<OutlineKey>) -> String {
    let winding = if even_odd { "0" } else { "1" };
    let fill = match fill {
        None => format!(r#""fill":{{"overprint":"0","type":"0","winding":"{winding}"}}"#),
        Some(c) => format!(
            r#""fill":{{"overprint":"0","primaryColor":"{}","screenSpec":"0,0,45000000,60,0","type":"1","winding":"{winding}"}}"#,
            color_string(c)
        ),
    };
    let (color, type_kv, width) = match outline {
        None => (color_string(Color::Gray(0)), "", 0),
        Some(k) => (color_string(k.color), r#""type":"0","#, k.width),
    };
    let outline = format!(
        r#""outline":{{"angle":"0","aspect":"100","behindFill":"0","color":"{color}","dashAdjust":"0","dashDotSpec":"0","dotLength":"0","endCaps":"0","joinType":"0","justification":"0","leftArrow":"|0","leftArrowAttributes":"0|0|0|0|0|0|0","matrix":"1,0,0,0,1,0","miterLimit":"11.478339999999999321289578801952302455902099609375","overlapArrow":"0","overprint":"0","projectMatrix":"1,0,0,0,1,0","rightArrow":"|0","rightArrowAttributes":"0|0|0|0|0|0|0","scaleWithObject":"0","screenSpec":"0,0,45000000,60,0","shareArrow":"0",{type_kv}"variableAttributes":"0|0","width":"{width}"}}"#
    );
    format!("{{{fill},{outline}}}")
}

struct Conv {
    cx: f64,
    cy: f64,
}

impl Conv {
    fn pt(&self, p: crate::model::Pt) -> (i32, i32) {
        (
            ((p.x - self.cx) * UNITS_PER_PT).round() as i32,
            ((p.y - self.cy) * UNITS_PER_PT).round() as i32,
        )
    }
}

/// Encode subpaths as CorelDRAW nodes: points plus one type byte per point.
///
/// `outline_only` sets bit 0x01 on every on-curve node, as CorelDRAW does for
/// curves that have an outline and no fill.
fn encode_nodes(
    subpaths: &[Subpath],
    conv: &Conv,
    outline_only: bool,
) -> (Vec<(i32, i32)>, Vec<u8>) {
    const CAN_MODIFY: u8 = 0x04;
    const CLOSED: u8 = 0x08;
    const LINE: u8 = 0x40;
    const CURVE: u8 = 0x80;
    const CONTROL: u8 = 0xc0;
    let mut pts = Vec::new();
    let mut types = Vec::new();
    for sp in subpaths {
        let start = conv.pt(sp.start);
        pts.push(start);
        types.push(if sp.closed {
            CLOSED | CAN_MODIFY
        } else {
            CAN_MODIFY
        });
        let mut last = start;
        for seg in &sp.segs {
            match *seg {
                Seg::Line(p) => {
                    let q = conv.pt(p);
                    pts.push(q);
                    types.push(LINE | CAN_MODIFY);
                    last = q;
                }
                Seg::Cubic(a, b, p) => {
                    pts.push(conv.pt(a));
                    types.push(CONTROL);
                    pts.push(conv.pt(b));
                    types.push(CONTROL);
                    let q = conv.pt(p);
                    pts.push(q);
                    types.push(CURVE | CAN_MODIFY);
                    last = q;
                }
            }
        }
        if sp.closed {
            if last != start {
                pts.push(start);
                types.push(LINE | CAN_MODIFY);
            }
            // the closing node repeats the start node
            let t = types.last_mut().expect("node");
            *t = (*t & !CAN_MODIFY) | CLOSED;
        }
    }
    if outline_only {
        for t in types.iter_mut().filter(|t| **t != CONTROL) {
            *t |= 0x01;
        }
    }
    (pts, types)
}

fn coords_arg(pts: &[(i32, i32)], types: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(4 + pts.len() * 9 + 8);
    v.extend_from_slice(&(pts.len() as u32).to_le_bytes());
    for (x, y) in pts {
        v.extend_from_slice(&x.to_le_bytes());
        v.extend_from_slice(&y.to_le_bytes());
    }
    v.extend_from_slice(types);
    v.extend_from_slice(&[0; 8]);
    v
}

fn style_arg(json: &str) -> Vec<u8> {
    let text = utf16z(json);
    let mut v = Vec::with_capacity(8 + text.len());
    v.extend_from_slice(&1u32.to_le_bytes());
    v.extend_from_slice(&((text.len() / 2) as u32).to_le_bytes());
    v.extend_from_slice(&text);
    v
}

fn u32_arg(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

/// Bounds of a shape in CDR units, tight and with half the outline added.
fn shape_bounds(shape: &Shape, conv: &Conv, outline_w: i32) -> Option<([i32; 4], [i32; 4])> {
    let b = bounds(&shape.subpaths)?;
    let (x0, y0) = conv.pt(crate::model::Pt::new(b[0], b[1]));
    let (x1, y1) = conv.pt(crate::model::Pt::new(b[2], b[3]));
    let tight = [x0, y1, x1, y0];
    let h = outline_w / 2;
    let outer = [x0 - h, y1 + h, x1 + h, y0 - h];
    Some((tight, outer))
}

fn union(a: &mut Option<[i32; 4]>, b: [i32; 4]) {
    *a = Some(match *a {
        None => b,
        Some(a) => [
            a[0].min(b[0]),
            a[1].max(b[1]),
            a[2].max(b[2]),
            a[3].min(b[3]),
        ],
    });
}

/// Summary numbers, also written into the file's metadata.
#[derive(Debug, Default, Clone)]
pub struct Stats {
    pub curves: usize,
    pub subpaths: usize,
    pub nodes: usize,
    pub max_nodes: usize,
    pub layers: usize,
    pub fills_none: usize,
    pub fills_uniform: usize,
    pub outlines_none: usize,
    pub outlines_solid: usize,
}

/// Write a drawing as a CorelDRAW X6 .cdr file.
pub fn write_cdr(d: &Drawing, seed: u64) -> Result<(Vec<u8>, Stats)> {
    let mut rng = Rng(seed);
    let conv = Conv {
        cx: d.width / 2.0,
        cy: d.height / 2.0,
    };
    let page_w = (d.width * UNITS_PER_PT).round() as i32;
    let page_h = (d.height * UNITS_PER_PT).round() as i32;
    let mut stats = Stats::default();

    let mut doc = Stream {
        num: STREAM_DOC,
        data: Vec::new(),
    };
    let master = Stream {
        num: STREAM_MASTER,
        data: tpl::MASTER_PAGE.to_vec(),
    };
    let mut page = Stream {
        num: STREAM_PAGE,
        data: Vec::new(),
    };
    let mut styles = Styles::new();

    // ---- page 1
    let page_spid = page.add(b"spid", &rng.guid());
    // page bbox/obbx need the drawing bounds: reserve their slots now (fixed size) and patch later
    let page_bbox_off = page.data.len();
    let page_bbox = page.add(b"bbox", &[0; 16]);
    let page_obbx_off = page.data.len();
    let page_obbx = page.add(b"obbx", &[0; 32]);

    let mut layers = Vec::new();
    let special_layer = |page: &mut Stream, rng: &mut Rng, flags: u32, loda: &[u8]| {
        let spid = page.add(b"spid", &rng.guid());
        let loda = page.add(b"loda", loda);
        Node::List(
            b"layr",
            vec![
                inline(b"flgs", &flags.to_le_bytes()),
                spid,
                Node::List(b"lgob", vec![loda]),
            ],
        )
    };
    layers.push(special_layer(
        &mut page,
        &mut rng,
        0x9801_000a,
        tpl::LAYER_GUIDES_REF,
    ));
    layers.push(special_layer(
        &mut page,
        &mut rng,
        0x9801_0008,
        tpl::LAYER_DESKTOP_REF,
    ));
    let mut page_guides = tpl::LAYER_PAGE_GUIDES.to_vec();
    page_guides[LAYER_PAGE_GUIDES_GUID..LAYER_PAGE_GUIDES_GUID + 16].copy_from_slice(&rng.guid());
    layers.push(special_layer(
        &mut page,
        &mut rng,
        0x9800_000a,
        &page_guides,
    ));

    let mut all_tight: Option<[i32; 4]> = None;
    let mut all_outer: Option<[i32; 4]> = None;
    let mut usdn = 4u32;
    // CorelDRAW lists the top-most layer and object first
    for layer in d.layers.iter().rev() {
        stats.layers += 1;
        let spid = page.add(b"spid", &rng.guid());
        let loda = build_args(
            CHUNK_LAYER,
            &[
                (ARG_GUID, rng.guid().to_vec()),
                (ARG_LAYER_COLOR, tpl::LAYER_USER[LAYER_USER_COLOR].to_vec()),
                (ARG_NAME, utf16z(&layer.name)),
            ],
        );
        let loda = page.add(b"loda", &loda);
        let mut children = vec![
            inline(b"flgs", &0x9800_0000u32.to_le_bytes()),
            spid,
            Node::List(b"lgob", vec![loda]),
        ];

        for shape in layer.shapes.iter().rev() {
            let outline = shape.stroke.map(|s| OutlineKey {
                color: s.color,
                width: {
                    let w = (s.width * UNITS_PER_PT).round() as i32;
                    if w <= 0 { HAIRLINE } else { w }
                },
            });
            let (pts, types) = encode_nodes(
                &shape.subpaths,
                &conv,
                shape.fill.is_none() && outline.is_some(),
            );
            if pts.is_empty() {
                continue;
            }
            let Some((tight, outer)) =
                shape_bounds(shape, &conv, outline.map(|o| o.width).unwrap_or(0))
            else {
                continue;
            };
            union(&mut all_tight, tight);
            union(&mut all_outer, outer);
            stats.curves += 1;
            stats.subpaths += shape.subpaths.len();
            stats.nodes += pts.len();
            stats.max_nodes = stats.max_nodes.max(pts.len());
            if shape.fill.is_some() {
                stats.fills_uniform += 1
            } else {
                stats.fills_none += 1
            }
            if outline.is_some() {
                stats.outlines_solid += 1
            } else {
                stats.outlines_none += 1
            }

            let fill_id = styles.fill_id(shape.fill);
            let outl_id = styles.outline_id(outline);
            let loda = build_args(
                CHUNK_CURVE,
                &[
                    (ARG_36B1, u32_arg(1)),
                    (
                        ARG_STYLE,
                        style_arg(&style_json(shape.fill, shape.even_odd, outline)),
                    ),
                    (ARG_TRANSFORM, u32_arg(1)),
                    (ARG_COORDS, coords_arg(&pts, &types)),
                    (ARG_FILL, u32_arg(fill_id)),
                    (ARG_OUTLINE, u32_arg(outl_id)),
                ],
            );
            let spid = page.add(b"spid", &rng.guid());
            let bbox = page.add(b"bbox", &bbox_bytes(tight));
            let mut ob = bbox_bytes(tight);
            ob.extend_from_slice(&bbox_bytes(outer));
            let obbx = page.add(b"obbx", &ob);
            let loda = page.add(b"loda", &loda);
            let ftil = page.add(b"ftil", tpl::FTIL_IDENTITY);
            let trfd = page.add(b"trfd", tpl::TRFD_IDENTITY);
            children.push(Node::List(
                b"obj ",
                vec![
                    inline(b"flgs", &0x0800_0200u32.to_le_bytes()),
                    spid,
                    bbox,
                    obbx,
                    inline(b"usdn", &usdn.to_le_bytes()),
                    Node::List(b"lgob", vec![loda, ftil, Node::List(b"trfl", vec![trfd])]),
                ],
            ));
            usdn += 1;
        }
        layers.push(Node::List(b"layr", children));
    }
    layers.push(special_layer(
        &mut page,
        &mut rng,
        0x9801_011a,
        tpl::LAYER_GRID_REF,
    ));

    let tight = all_tight.unwrap_or([0; 4]);
    let outer = all_outer.unwrap_or([0; 4]);
    page.data[page_bbox_off..page_bbox_off + 16].copy_from_slice(&bbox_bytes(tight));
    let mut ob = bbox_bytes(tight);
    ob.extend_from_slice(&bbox_bytes(outer));
    page.data[page_obbx_off..page_obbx_off + 32].copy_from_slice(&ob);

    // ---- document data: page setup, preferences, bounds, styles
    let mut mcfg = tpl::MCFG.to_vec();
    put_i32(&mut mcfg, MCFG_PAGE_W, page_w);
    put_i32(&mut mcfg, MCFG_PAGE_H, page_h);
    put_i32(&mut mcfg, MCFG_PAGE_X0, -page_w / 2);
    put_i32(&mut mcfg, MCFG_PAGE_Y0, -page_h / 2);
    let mcfg = doc.add(b"mcfg", &mcfg);
    let pref = doc.add(b"pref", tpl::PREF);
    let ptrt = doc.add(b"ptrt", &bbox_bytes(outer));

    let mut filt = Vec::new();
    let mut rec = tpl::FILD_NONE.to_vec();
    put_u32(&mut rec, FILD_ID, 1);
    filt.push(Node::List(b"filc", vec![doc.add(b"fild", &rec)]));
    for (i, c) in styles.fills.iter().enumerate() {
        let mut rec = tpl::FILD_SOLID.to_vec();
        put_u32(&mut rec, FILD_ID, i as u32 + 2);
        let cb = color_bytes(*c);
        rec[FILD_SOLID_COLOR..FILD_SOLID_COLOR + 12].copy_from_slice(&cb);
        let mut g = Rng(fnv(&cb, 0x66696c64));
        rec[FILD_GUID..FILD_GUID + 16].copy_from_slice(&g.guid());
        filt.push(Node::List(b"filc", vec![doc.add(b"fild", &rec)]));
    }

    let mut otlt = Vec::new();
    let mut rec = tpl::OUTL_NONE.to_vec();
    put_u32(&mut rec, OUTL_ID, 1);
    otlt.push(doc.add(b"outl", &rec));
    for (i, k) in styles.outlines.iter().enumerate() {
        let mut rec = tpl::OUTL_SOLID.to_vec();
        put_u32(&mut rec, OUTL_ID, i as u32 + 2);
        let cb = color_bytes(k.color);
        rec[OUTL_COLOR_A..OUTL_COLOR_A + 12].copy_from_slice(&cb);
        rec[OUTL_COLOR_B..OUTL_COLOR_B + 12].copy_from_slice(&cb);
        rec[OUTL_TYPE..OUTL_TYPE + 2].copy_from_slice(&2u16.to_le_bytes()); // solid
        put_i32(&mut rec, OUTL_WIDTH, k.width);
        let mut key = cb.to_vec();
        key.extend_from_slice(&k.width.to_le_bytes());
        let mut g = Rng(fnv(&key, 0x6f75746c));
        rec[OUTL_GUID..OUTL_GUID + 16].copy_from_slice(&g.guid());
        otlt.push(doc.add(b"outl", &rec));
    }

    // ---- master page (copied: guides, desktop and grid layers)
    let master_page = Node::List(
        b"page",
        vec![
            inline(b"flgs", &0x9001_0040u32.to_le_bytes()),
            reference(b"spid", STREAM_MASTER, 16, 0),
            reference(b"bbox", STREAM_MASTER, 16, 16),
            reference(b"obbx", STREAM_MASTER, 32, 32),
            Node::List(
                b"gobj",
                vec![
                    master_layer(0x9801_000a, 64, 80, 133),
                    master_layer(0x9801_0008, 213, 229, 123),
                    master_layer(0x9801_011a, 352, 368, 135),
                ],
            ),
        ],
    );

    let root = Node::List(
        b"CDRG",
        vec![
            inline(b"fver", &[0x40, 0x06, 0x01, 0x00, 0x00, 0x00, 0x10, 0x00]),
            inline(b"vrsn", &1600u16.to_le_bytes()),
            Node::List(
                b"doc ",
                vec![
                    mcfg,
                    pref,
                    ptrt,
                    Node::List(b"filt", filt),
                    Node::List(b"otlt", otlt),
                    inline(b"stlt", &[0, 0, 0, 0]),
                ],
            ),
            master_page,
            Node::List(
                b"page",
                vec![
                    inline(b"flgs", &0x9000_0040u32.to_le_bytes()),
                    page_spid,
                    page_bbox,
                    page_obbx,
                    Node::List(b"gobj", layers),
                ],
            ),
        ],
    );
    let mut root_bytes = Vec::new();
    root.write(&mut root_bytes);
    // the outer node is RIFF, not LIST
    root_bytes[..4].copy_from_slice(b"RIFF");

    let zip = package(
        d,
        &stats,
        &mut rng,
        page_w,
        page_h,
        &root_bytes,
        &doc.data,
        &master.data,
        &page.data,
    )?;
    Ok((zip, stats))
}

fn master_layer(flags: u32, spid_off: usize, loda_off: usize, loda_len: usize) -> Node {
    Node::List(
        b"layr",
        vec![
            inline(b"flgs", &flags.to_le_bytes()),
            reference(b"spid", STREAM_MASTER, 16, spid_off),
            Node::List(
                b"lgob",
                vec![reference(b"loda", STREAM_MASTER, loda_len, loda_off)],
            ),
        ],
    )
}

/// Blank 24-bit BMP thumbnail with the page's aspect ratio.
fn blank_bmp(page_w: i32, page_h: i32, max: u32) -> Vec<u8> {
    let (w, h) = if page_w >= page_h {
        (
            max,
            ((max as f64) * page_h as f64 / page_w as f64)
                .round()
                .max(1.0) as u32,
        )
    } else {
        (
            ((max as f64) * page_w as f64 / page_h as f64)
                .round()
                .max(1.0) as u32,
            max,
        )
    };
    let row = (w * 3).div_ceil(4) * 4;
    let img = row * h;
    let mut b = Vec::with_capacity(54 + img as usize);
    b.extend_from_slice(b"BM");
    b.extend_from_slice(&(54 + img).to_le_bytes());
    b.extend_from_slice(&[0; 4]);
    b.extend_from_slice(&54u32.to_le_bytes());
    b.extend_from_slice(&40u32.to_le_bytes());
    b.extend_from_slice(&w.to_le_bytes());
    b.extend_from_slice(&h.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&24u16.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    b.extend_from_slice(&img.to_le_bytes());
    b.extend_from_slice(&3780u32.to_le_bytes());
    b.extend_from_slice(&3780u32.to_le_bytes());
    b.extend_from_slice(&[0; 8]);
    b.resize(54 + img as usize, 0xff);
    b
}

#[allow(clippy::too_many_arguments)]
fn package(
    d: &Drawing,
    stats: &Stats,
    rng: &mut Rng,
    page_w: i32,
    page_h: i32,
    root: &[u8],
    doc: &[u8],
    master: &[u8],
    page: &[u8],
) -> Result<Vec<u8>> {
    let inches = |u: i32| u as f64 / UNITS_PER_INCH;
    let metadata = format!(
        include_str!("../assets/metadata.xml.in"),
        doc_id = guid_string(&rng.guid()),
        num_layers = stats.layers + 3,
        page_w = page_w,
        page_h = page_h,
        page_dims = format!("{:.4} x {:.4} in", inches(page_w), inches(page_h)),
        orientation = if page_w > page_h { 2 } else { 1 },
        curves = stats.curves,
        subpaths = stats.subpaths,
        nodes = stats.nodes,
        max_nodes = stats.max_nodes,
        fills_none = stats.fills_none,
        fills_uniform = stats.fills_uniform,
        outlines_none = stats.outlines_none,
        outlines_solid = stats.outlines_solid,
    );
    let layer_names: String = d
        .layers
        .iter()
        .map(|l| {
            format!(
                "                    <rdf:li>{}</rdf:li>",
                xml_escape(&l.name)
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let textinfo = format!(
        include_str!("../assets/textinfo.xml.in"),
        layer_names = layer_names
    );

    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let files: Vec<(&str, &[u8], SimpleFileOptions)> = vec![
        (
            "mimetype",
            b"application/x-vnd.corel.draw.document+zip",
            stored,
        ),
        ("content/data/data1.dat", doc, deflated),
        ("content/data/masterPage.dat", master, deflated),
        ("content/data/page1.dat", page, deflated),
        (
            "content/dataFileList.dat",
            b"data1.dat\nmasterPage.dat\npage1.dat",
            deflated,
        ),
        ("content/root.dat", root, deflated),
    ];
    for (name, data, opt) in files {
        zip.start_file(name, opt)?;
        zip.write_all(data)?;
    }
    let thumb = blank_bmp(page_w, page_h, 256);
    let extra: Vec<(&str, &[u8])> = vec![
        ("metadata/thumbnails/thumbnail.bmp", &thumb),
        ("metadata/thumbnails/page1.bmp", &thumb),
        ("color/color.xml", tpl::COLOR_XML),
        (
            "color/profiles/rgb/srgb color space profile.icm",
            tpl::SRGB_ICM,
        ),
        (
            "color/profiles/grayscale/dot gain 20%.icc",
            tpl::DOTGAIN_ICC,
        ),
        ("metadata/textinfo.xml", textinfo.as_bytes()),
        ("color/docPalette.xml", tpl::DOC_PALETTE),
        ("styles/document.cdss", tpl::DOCUMENT_CDSS),
        ("metadata/metadata.xml", metadata.as_bytes()),
        ("links.xml", tpl::LINKS_XML),
    ];
    for (name, data) in extra {
        zip.start_file(name, deflated)?;
        zip.write_all(data)?;
    }
    Ok(zip.finish()?.into_inner())
}

/// Seed for GUIDs, derived from the input so the same input gives the same file.
pub fn seed_for(input: &[u8]) -> u64 {
    fnv(input, 0)
}
