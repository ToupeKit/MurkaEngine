//! The scene editor's collision outline (`docs/collision-editor.md` §6, C8b): the scene
//! document gives each physics object the shapes its body is built from, in the object's
//! own frame.

use std::rc::Rc;

use murka_core::vfs::{MemoryVfs, Vfs};
use murka_runtime::ScenePreview;

const MANIFEST: &str = "mproj 1\nname = \"Demo\"\npackage = \"com.example.demo\"\n\
    mainScene = \"Main\"\ndisplay = {width: 1280, height: 720, stretch: \"expand\"}\n\
    scenes = {Main: {script: res(\"main.murka\")}}\n";

/// The left half of a 100×100 square.
const LEFT: &str =
    "mcol 1\nsize = [100, 100]\nshapes = [{rect: [-25, 0, 50, 100]}, {circle: [25, 25, 10]}]\n";

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        let mut writer = e.write_header().unwrap();
        // The lower half is opaque.
        let data: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                let a = if i / w >= h / 2 { 255u8 } else { 0 };
                [255u8, 0, 0, a]
            })
            .collect();
        writer.write_image_data(&data).unwrap();
    }
    out
}

fn doc(main: &str) -> String {
    let v = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.murka", "")
        .unwrap()
        .with_file("pictures/half.png", png(40, 40))
        .unwrap()
        .with_file("collisions/left.mcol", LEFT)
        .unwrap();
    let base: Rc<dyn Vfs> = Rc::new(v);
    let mut p = ScenePreview::new(base);
    p.load(&[("main.murka".to_owned(), main.to_owned())], "Main")
}

#[test]
fn physics_objects_carry_their_outline() {
    // No physics: no outline.
    let j = doc("create.Square(\"A\", 0, 0, 40, 20)\n");
    assert!(j.contains("\"collision\":null"), "{j}");
    // A box (Automatic without a picture), 2× wider object.
    let j = doc("create.Square(\"A\", 0, 0, 40, 20)\nA.type = static\n");
    assert!(
        j.contains("\"collision\":{\"kind\":\"box\",\"pieces\":[[[-20,-10],[20,-10],[20,10],[-20,10]]],\"circles\":[],\"capsules\":[]}"),
        "{j}"
    );
    assert!(
        doc("create.Circle(\"A\", 0, 0, 10)\nA.type = dynamic\n")
            .contains("\"collision\":{\"kind\":\"circle\",\"pieces\":[],\"circles\":[[0,0,10]]"),
    );
    // The traced picture: the lower half.
    let j = doc("create.Picture(\"A\", 0, 0, \"pictures/half.png\")\nA.type = dynamic\n");
    assert!(j.contains("\"kind\":\"outline\""), "{j}");
    assert!(j.contains("[-20,-20]") && j.contains("[20,0]"), "{j}");
    // A file, stretched to the object (200×100 from 100×100) and mirrored by flipX.
    let j = doc(
        "create.Square(\"A\", 0, 0, 200, 100)\nA.type = dynamic\nA.flipX = true\n\
         A.collision = load.collision(\"collisions/left.mcol\")\n",
    );
    assert!(j.contains("\"kind\":\"file\""), "{j}");
    assert!(j.contains("[100,-50]") && j.contains("[0,50]"), "{j}");
    assert!(j.contains("\"circles\":[[-50,25,10]]"), "{j}");
    // A missing file: no outline and a warning on the object.
    let j = doc("create.Square(\"A\", 0, 0, 20, 20)\nA.type = dynamic\n\
         A.collision = load.collision(\"collisions/nope.mcol\")\n");
    assert!(j.contains("\"collision\":null"), "{j}");
    assert!(
        j.contains("cannot read the collision file 'collisions/nope.mcol'"),
        "{j}"
    );
    assert!(
        j.contains("\"collisions\":[\"collisions/left.mcol\"]"),
        "{j}"
    );
}
