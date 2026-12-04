//! SVG output, used to preview what was read from the .ai file.

use std::fmt::Write;

use crate::model::{Drawing, Seg};

pub fn to_svg(d: &Drawing) -> String {
    let mut s = String::new();
    let _ = writeln!(
        s,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}pt" height="{h}pt" viewBox="0 0 {w} {h}">"#,
        w = d.width,
        h = d.height
    );
    let _ = writeln!(s, r#"<rect width="100%" height="100%" fill="white"/>"#);
    // flip y: PDF is y-up
    let _ = writeln!(s, r#"<g transform="matrix(1 0 0 -1 0 {})">"#, d.height);
    for layer in &d.layers {
        let _ = writeln!(s, r#"<g id="{}">"#, xml_escape(&layer.name));
        for shape in &layer.shapes {
            let mut p = String::new();
            for sp in &shape.subpaths {
                let _ = write!(p, "M{:.3} {:.3}", sp.start.x, sp.start.y);
                for seg in &sp.segs {
                    match seg {
                        Seg::Line(a) => {
                            let _ = write!(p, "L{:.3} {:.3}", a.x, a.y);
                        }
                        Seg::Cubic(a, b, c) => {
                            let _ = write!(
                                p,
                                "C{:.3} {:.3} {:.3} {:.3} {:.3} {:.3}",
                                a.x, a.y, b.x, b.y, c.x, c.y
                            );
                        }
                    }
                }
                if sp.closed {
                    p.push('Z');
                }
            }
            let fill = shape.fill.map(|c| c.hex()).unwrap_or_else(|| "none".into());
            let rule = if shape.even_odd { "evenodd" } else { "nonzero" };
            let stroke = match shape.stroke {
                Some(st) => format!(
                    r#" stroke="{}" stroke-width="{:.3}""#,
                    st.color.hex(),
                    st.width.max(0.25)
                ),
                None => String::new(),
            };
            let _ = writeln!(
                s,
                r#"<path d="{p}" fill="{fill}" fill-rule="{rule}"{stroke}/>"#
            );
        }
        let _ = writeln!(s, "</g>");
    }
    let _ = writeln!(s, "</g>\n</svg>");
    s
}

pub fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
