//! End-to-end tests on small hand-made Illustrator-style PDFs.

use std::io::Read;

use lopdf::{Document, Object, Stream, dictionary};

/// Build a one-page PDF with two optional-content layers ("Cut", "Engrave").
fn make_pdf(content: &str, hidden_engrave: bool) -> Vec<u8> {
    let mut doc = Document::with_version("1.6");
    let pages_id = doc.new_object_id();
    let cut =
        doc.add_object(dictionary! { "Type" => "OCG", "Name" => Object::string_literal("Cut") });
    let engrave = doc
        .add_object(dictionary! { "Type" => "OCG", "Name" => Object::string_literal("Engrave") });
    let content_id = doc.add_object(Stream::new(dictionary! {}, content.as_bytes().to_vec()));
    let page_id = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages_id,
        "MediaBox" => vec![0.into(), 0.into(), 288.into(), 144.into()],
        "Contents" => content_id,
        "Resources" => dictionary! {
            "Properties" => dictionary! { "MC0" => cut, "MC1" => engrave },
        },
    });
    doc.objects.insert(
        pages_id,
        Object::Dictionary(
            dictionary! { "Type" => "Pages", "Kids" => vec![page_id.into()], "Count" => 1 },
        ),
    );
    let off: Vec<Object> = if hidden_engrave {
        vec![engrave.into()]
    } else {
        vec![]
    };
    let catalog = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
        "OCProperties" => dictionary! {
            "OCGs" => vec![cut.into(), engrave.into()],
            "D" => dictionary! { "OFF" => off },
        },
    });
    doc.trailer.set("Root", catalog);
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

fn unzip(cdr: &[u8], name: &str) -> Vec<u8> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(cdr)).unwrap();
    let mut f = z.by_name(name).unwrap();
    let mut v = Vec::new();
    f.read_to_end(&mut v).unwrap();
    v
}

const CONTENT: &str = "
0 0 288 144 re W n
/OC /MC1 BDC
0 0 1 rg
10 10 50 40 re f
0.2 0.3 0.4 0.1 k
100 20 m 140 20 l 140 60 l 100 60 l h 110 30 m 130 30 l 130 50 l 110 50 l h f*
EMC
/OC /MC0 BDC
1 0 0 RG 0.072 w
q 2 0 0 2 0 0 cm 100 10 m 120 10 l 120 30 l S Q
0 G 0 w
200 100 m 210 120 220 80 230 100 c 230 100 l h S
BT /F1 12 Tf (hi) Tj ET
EMC
";

#[test]
fn converts_layers_colors_and_paths() {
    let pdf = make_pdf(CONTENT, false);
    let drawing = ai2cdr::ai::read_ai(&pdf).unwrap();
    assert_eq!(drawing.width, 288.0);
    assert_eq!(drawing.height, 144.0);
    let names: Vec<_> = drawing.layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["Engrave", "Cut"]);

    let engrave = &drawing.layers[0].shapes;
    assert_eq!(engrave.len(), 2);
    assert_eq!(engrave[0].fill, Some(ai2cdr::model::Color::Rgb(0, 0, 255)));
    assert!(engrave[1].even_odd);
    assert_eq!(engrave[1].subpaths.len(), 2);

    let cut = &drawing.layers[1].shapes;
    assert_eq!(cut.len(), 2);
    let s0 = cut[0].stroke.unwrap();
    assert_eq!(s0.color, ai2cdr::model::Color::Rgb(255, 0, 0));
    assert!(
        (s0.width - 0.144).abs() < 1e-9,
        "width scaled by the 2x transform"
    );
    assert!(!cut[0].subpaths[0].closed, "open path stays open");
    assert_eq!(
        cut[0].subpaths[0].segs[1].end(),
        ai2cdr::model::Pt::new(240.0, 60.0)
    );
    assert!(drawing.warnings.iter().any(|w| w.contains("text")));
    assert!(
        !drawing.warnings.iter().any(|w| w.contains("clipping")),
        "artboard clip is fine"
    );

    let (cdr, _, stats) = ai2cdr::convert_bytes(&pdf).unwrap();
    if let Ok(dir) = std::env::var("AI2CDR_TEST_DUMP") {
        std::fs::write(format!("{dir}/synthetic.ai"), &pdf).unwrap();
        std::fs::write(format!("{dir}/synthetic.cdr"), &cdr).unwrap();
    }
    assert_eq!(stats.curves, 4);
    assert_eq!(stats.layers, 2);
    assert_eq!(
        unzip(&cdr, "mimetype"),
        b"application/x-vnd.corel.draw.document+zip"
    );
    let root = unzip(&cdr, "content/root.dat");
    assert_eq!(&root[..4], b"RIFF");
    assert_eq!(&root[8..12], b"CDRG");
    assert_eq!(
        u32::from_le_bytes(root[4..8].try_into().unwrap()) as usize,
        root.len() - 8
    );

    // page size in mcfg: 4in x 2in
    let data1 = unzip(&cdr, "content/data/data1.dat");
    assert_eq!(
        i32::from_le_bytes(data1[12..16].try_into().unwrap()),
        4 * 254000
    );
    assert_eq!(
        i32::from_le_bytes(data1[16..20].try_into().unwrap()),
        2 * 254000
    );

    let textinfo = String::from_utf8(unzip(&cdr, "metadata/textinfo.xml")).unwrap();
    assert!(
        textinfo.contains("<rdf:li>Cut</rdf:li>") && textinfo.contains("<rdf:li>Engrave</rdf:li>")
    );

    // same input, same output
    let (again, _, _) = ai2cdr::convert_bytes(&pdf).unwrap();
    assert_eq!(
        unzip(&cdr, "content/data/page1.dat"),
        unzip(&again, "content/data/page1.dat")
    );
}

#[test]
fn skips_hidden_layers() {
    let pdf = make_pdf(CONTENT, true);
    let d = ai2cdr::ai::read_ai(&pdf).unwrap();
    assert_eq!(d.layers.len(), 1);
    assert_eq!(d.layers[0].name, "Cut");
    assert!(
        d.warnings
            .iter()
            .any(|w| w.contains("Hidden layer \"Engrave\""))
    );
}

#[test]
fn warns_about_clipping_masks() {
    let pdf = make_pdf("q 10 10 20 20 re W n 0 0 100 100 re f Q", false);
    let d = ai2cdr::ai::read_ai(&pdf).unwrap();
    assert!(d.warnings.iter().any(|w| w.contains("clipping mask")));
}

#[test]
fn rejects_non_pdf_ai() {
    let err =
        ai2cdr::ai::read_ai(b"%!PS-Adobe-3.0\n%%Creator: Adobe Illustrator(R) 8.0\n").unwrap_err();
    assert!(err.to_string().contains("PDF Compatible"));
}

#[test]
fn rejects_empty_drawing() {
    let pdf = make_pdf("BT ET", false);
    assert!(ai2cdr::ai::read_ai(&pdf).is_err());
}
