//! Documentation of the engine API for error hints and (later) the editor's autocomplete
//! (`docs/murkapl.md` §22.1, `docs/engine-api.md`). One entry per engine module, module
//! member, engine class member, handler event and special argument kind. A test checks that
//! every registered engine native and property has an entry.

use murka_i18n::t;
use murka_lang::Doc;
use murka_lang::docs::{example_label, note_line, usage_label};

/// `usage:` and `example:` of property `name` of engine class `class` (`GameObject`
/// members also apply to `Text` and script classes), for a wrong value.
pub(crate) fn property_hints(class: &str, name: &str) -> Vec<String> {
    let find = |c: &str| {
        let key = format!("{c}.{name}");
        DOCS.iter().find(|d| d.name == key)
    };
    // A part's property (`body.friction`) is documented under its part (`Body.friction`).
    let part = || {
        let (part, member) = name.split_once('.')?;
        let named = match part {
            "scroll" => Some("ScrollPosition"),
            "knob" => Some("JoystickKnob"),
            "direction" => Some("JoystickDirection"),
            _ => None,
        };
        if let Some(named) = named {
            let key = format!("{named}.{member}");
            return DOCS.iter().find(|d| d.name == key);
        }
        let mut chars = part.chars();
        let first = chars.next()?.to_ascii_uppercase();
        let key = format!("{first}{}.{member}", chars.as_str());
        DOCS.iter().find(|d| d.name == key)
    };
    let Some(doc) = find(class).or_else(|| find("GameObject")).or_else(part) else {
        return Vec::new();
    };
    let mut hints = usage_example(doc);
    if class == "Text" && name == "size" {
        // `T.size = 20` meant bigger letters.
        hints.push(note_line(&t!(DocsHintTextSizeNote)));
    }
    hints
}

/// `usage:` and `example:` of the entry `key` (`game.paused`, `camera.zoom`).
pub(crate) fn doc_hints(key: &str) -> Vec<String> {
    match DOCS.iter().find(|d| d.name == key) {
        Some(doc) => usage_example(doc),
        None => Vec::new(),
    }
}

/// The `usage:` and `example:` lines of `doc` (code stays English, the labels follow the
/// process language).
fn usage_example(doc: &Doc) -> Vec<String> {
    vec![
        format!("{} {}", usage_label(), doc.usage),
        format!("{} {}", example_label(), doc.example),
    ]
}

/// `usage:`, `example:` and a note for the short form `Enemy[index]`, under the errors of a
/// numbered object (`docs/m15.1.md` §3.2). The form is the user's, not `find.objectAt`'s.
pub(crate) fn numbered_object_hints() -> Vec<String> {
    vec![
        format!("{} Name[index]", usage_label()),
        format!("{} Enemy[0].x = 100", example_label()),
        note_line(&t!(DocsHintNumberedNote)),
    ]
}

/// The hints for a value that is not a color (`A.color = "red"`): the forms a color can
/// have.
pub(crate) fn color_hints(class: &str) -> Vec<String> {
    let mut hints = property_hints(class, "color");
    hints.push(note_line(&t!(DocsHintColorNote)));
    hints
}

/// Under a wrong letter size of a text (`T.fontSize = 20`, `T.size = 20`). The hint line
/// is the message `docs.hint.text_size_note` (same English text).
pub(crate) const TEXT_SIZE_NOTE: &str =
    "a text's size is its touch box, measured from the letters; scale makes the letters bigger";

/// Registered with the VM together with the bindings (`modules::register_modules`).
pub(crate) static DOCS: &[Doc] = &[
    // ---- how to write some kinds of arguments ------------------------------------------
    Doc::param_note(
        "param.color",
        "a color is one value: RGB(255, 255, 255), RGBA(255, 0, 0, 50) or \"#ffffff\"",
    )
    .often_split(),
    Doc::param_note("param.name", "a name is a text in quotes: \"Player\""),
    Doc::param_note(
        "param.path",
        "a file path is a text in quotes, relative to the project folder: \"cat.png\"",
    ),
    // ---- prelude -----------------------------------------------------------------------
    Doc::function(
        "RGB",
        "RGB(red, green, blue)",
        "a color; each part from 0 to 255",
        "Player.color = RGB(255, 200, 0)",
    )
    .aliases(&["rgb", "Rgb", "color", "Color"]),
    Doc::function(
        "RGBA",
        "RGBA(red, green, blue, alpha)",
        "a color with alpha from 0 (invisible) to 100 (solid)",
        "Shadow.color = RGBA(0, 0, 0, 50)",
    )
    .aliases(&["rgba", "Rgba"]),
    Doc::constant(
        "dynamic",
        "obj.type = dynamic",
        "a physics body that falls and is pushed",
        "type = dynamic",
    )
    .notes(&[
        "it gets a rectangle of its size (a circle for create.Circle) to collide with",
        "for a Joystick (Move.type = dynamic): it appears where the finger lands",
    ])
    .aliases(&["Dynamic", "DYNAMIC", "rigid"]),
    Doc::constant(
        "static",
        "obj.type = static",
        "a physics body that never moves",
        "Ground.type = static",
    )
    .notes(&["floors, walls and platforms: they stop dynamic objects"])
    .aliases(&["Static", "STATIC", "solid"]),
    Doc::constant(
        "kinematic",
        "obj.type = kinematic",
        "a physics body moved only by code",
        "Lift.type = kinematic",
    )
    .notes(&[
        "it collides only after you set its shape: Lift.body.shape = \"box\"",
        "move it with Lift.move(dx, dy); it pushes dynamic objects and carries them",
    ])
    .aliases(&["Kinematic", "KINEMATIC"]),
    // The shape words of `body.shape` (`docs/m16.md` §2): bare only after `body.shape =`.
    Doc::constant(
        "shapeWord.auto",
        "obj.body.shape = auto",
        "the picture's outline (a rectangle without a picture, a circle for circles)",
        "Cat.body.shape = auto",
    )
    .notes(&["the same as \"auto\" in quotes; without quotes only after body.shape ="])
    .aliases(&["Auto", "automatic", "default"]),
    Doc::constant(
        "shapeWord.box",
        "obj.body.shape = box",
        "a rectangle of the object's size",
        "Cat.body.shape = box",
    )
    .notes(&["the same as \"box\" in quotes; without quotes only after body.shape ="])
    .aliases(&["Box", "rect", "rectangle", "square"]),
    Doc::constant(
        "shapeWord.circle",
        "obj.body.shape = circle",
        "a circle that fits the object",
        "Ball.body.shape = circle",
    )
    .notes(&["the same as \"circle\" in quotes; without quotes only after body.shape ="])
    .aliases(&["Circle", "round", "ball"]),
    Doc::constant(
        "shapeWord.texture",
        "obj.body.shape = texture",
        "always the picture's outline",
        "Cat.body.shape = texture",
    )
    .notes(&["in a class body too: body.shape = texture is the outline, not the texture property"])
    .aliases(&["Texture", "outline", "picture"]),
    Doc::constant(
        "shapeWord.collision",
        "obj.body.shape = collision",
        "the shapes of obj.collision = load.collision(path)",
        "Cat.body.shape = collision",
    )
    .notes(&["the same as \"collision\" in quotes; without quotes only after body.shape ="])
    .aliases(&["Collision", "collider"]),
    Doc::constant(
        "vertical",
        "Shop.direction = vertical",
        "a scroll that moves up and down (the default)",
        "Shop.direction = vertical",
    )
    .notes(&["the same as \"vertical\" in quotes"])
    .aliases(&["Vertical", "VERTICAL", "updown", "y"]),
    Doc::constant(
        "fixed",
        "Move.type = fixed",
        "a joystick that is always shown at the center of its rectangle (the default)",
        "Move.type = fixed",
    )
    .notes(&[
        "the same as \"fixed\" in quotes; inside a class write type = \"fixed\" (there \
         fixed is the object's own fixed property)",
        "obj.fixed = true is another thing: it keeps an object on the screen",
    ]),
    Doc::constant(
        "following",
        "Move.type = following",
        "a joystick that appears where the finger lands and follows a finger that goes \
         further than its radius",
        "Move.type = following",
    )
    .notes(&["the same as \"following\" in quotes; hidden while nobody holds it"])
    .aliases(&["Following", "follow", "floating"]),
    Doc::constant(
        "horizontal",
        "Shop.direction = horizontal",
        "a scroll that moves left and right",
        "Shop.direction = horizontal",
    )
    .notes(&["the same as \"horizontal\" in quotes"])
    .aliases(&["Horizontal", "HORIZONTAL", "leftright", "x"]),
    Doc::constant(
        "both",
        "Shop.direction = both",
        "a scroll that moves in every direction",
        "Map.direction = both",
    )
    .notes(&["the same as \"both\" in quotes"])
    .aliases(&["Both", "BOTH", "free", "all"]),
    // ---- create ------------------------------------------------------------------------
    Doc::module(
        "create",
        "makes objects",
        "create.Square(\"Wall\", 0, -300, 600, 40)",
        &["create.Square", "create.Circle", "create.Text", "create.Picture"],
    ),
    Doc::function(
        "create.Square",
        "create.Square(name, x, y, width, height)",
        "a rectangle object",
        "create.Square(\"Wall\", 0, -300, 600, 40)",
    )
    .aliases(&["Rect", "Rectangle", "Box"]),
    Doc::function(
        "create.Circle",
        "create.Circle(name, x, y, radius)",
        "a circle object",
        "create.Circle(\"Ball\", 0, 0, 25)",
    )
    .aliases(&["Ball"]),
    Doc::function(
        "create.Text",
        "create.Text(name, x, y, scale, color, text)",
        "a text object",
        "create.Text(\"Score\", 0, 300, 1, RGB(255, 255, 255), \"Score: 0\")",
    )
    .aliases(&["Label"]),
    Doc::function(
        "create.Picture",
        "create.Picture(name, x, y, path)",
        "an object showing a picture (its own size, or width x height)",
        "create.Picture(\"Cat\", 0, 0, \"pictures/cat.png\")",
    )
    .more_usage(&["create.Picture(name, x, y, path, width, height)"])
    .notes(&["give both width and height, or neither (then the picture's own size is used)"])
    .aliases(&["Image", "Sprite", "Texture", "image", "sprite"]),
    Doc::function(
        "create.Animation",
        "create.Animation(name, picture, ...)",
        "a frame animation: a name for a list of pictures",
        "create.Animation(\"CatRun\", \"cat1.png\", \"cat2.png\")",
    )
    .notes(&[
        "then play it on an object: Player.animation.play(\"CatRun\", 12, true)",
        "the pictures are loaded at once: a missing file is an error of this line",
    ])
    .aliases(&["Anim", "anim", "AnimatedSprite", "SpriteAnimation", "Frames"]),
    // The lowercase spellings (`docs/m15.1.md` §4) show the capitalized form: one canonical way
    // to write it, the same usage and example in every error.
    Doc::function(
        "create.square",
        "create.Square(name, x, y, width, height)",
        "a rectangle object (create.square works too)",
        "create.square(\"Wall\", 0, -300, 600, 40)",
    ),
    Doc::function(
        "create.circle",
        "create.Circle(name, x, y, radius)",
        "a circle object (create.circle works too)",
        "create.circle(\"Ball\", 0, 0, 25)",
    ),
    Doc::function(
        "create.text",
        "create.Text(name, x, y, scale, color, text)",
        "a text object (create.text works too)",
        "create.text(\"Score\", 0, 300, 1, RGB(255, 255, 255), \"Score: 0\")",
    ),
    Doc::function(
        "create.picture",
        "create.Picture(name, x, y, path)",
        "an object showing a picture (create.picture works too)",
        "create.picture(\"Cat\", 0, 0, \"pictures/cat.png\")",
    )
    .more_usage(&["create.Picture(name, x, y, path, width, height)"]),
    Doc::function(
        "create.animation",
        "create.Animation(name, picture, ...)",
        "a frame animation (create.animation works too)",
        "create.animation(\"CatRun\", \"cat1.png\", \"cat2.png\")",
    ),
    Doc::function(
        "create.Scroll",
        "create.Scroll(name, x, y, width, height)",
        "a scrolling area: the objects in it move together inside it and are cut off at its \
         edges",
        "create.Scroll(\"Shop\", 0, 0, 600, 800)",
    )
    .notes(&[
        "put objects in it by name: Shop.objects = \"Skin1\", \"Skin2\", \"Back\"",
        "it is invisible; give it a color or a picture for a background: Shop.color = \
         RGB(40, 40, 40)",
        "it moves with the camera like every object; Shop.fixed = true keeps it on the screen",
    ])
    .aliases(&["ScrollView", "ScrollArea", "List", "ListView", "Scroller", "scrollView"]),
    Doc::function(
        "create.scroll",
        "create.Scroll(name, x, y, width, height)",
        "a scrolling area (create.scroll works too)",
        "create.scroll(\"Shop\", 0, 0, 600, 800)",
    ),
    Doc::function(
        "create.Joystick",
        "create.Joystick(name, x, y, width, height, radius)",
        "an on-screen joystick: the rectangle is where a finger can start it, radius is how \
         far the knob moves",
        "create.Joystick(\"Move\", -400, -250, 500, 500, 100)",
    )
    .notes(&[
        "read it in update: Cat.move(Move.direction.x * 300 * dt, Move.direction.y * 300 * dt)",
        "Move.strength is 0 to 100, Move.angle is in degrees (0 = up, 90 = right)",
        "Move.type = fixed (default), dynamic or following; Move.fixed = true keeps it on \
         the screen when the camera moves",
    ])
    .aliases(&[
        "Stick",
        "stick",
        "Joy",
        "Joypad",
        "Gamepad",
        "VirtualJoystick",
        "Thumbstick",
        "Dpad",
    ]),
    Doc::function(
        "create.joystick",
        "create.Joystick(name, x, y, width, height, radius)",
        "an on-screen joystick (create.joystick works too)",
        "create.joystick(\"Move\", -400, -250, 500, 500, 100)",
    ),
    Doc::function(
        "create.scene",
        "create.Scene(name)",
        "removed: scenes are made in the editor",
        "scene.switch(\"Menu\")",
    ),
    Doc::function(
        "create.Scene",
        "create.Scene(name)",
        "removed: scenes are made in the editor",
        "scene.switch(\"Menu\")",
    ),
    Doc::property(
        "create.class",
        "create.class.ClassName(name, x, y)",
        "an object of one of your classes",
        "create.class.Player(\"Player\", 0, 0)",
    ),
    Doc::property(
        "create.shape",
        "create.shape.Square(name, x, y, width, height)",
        "a shape, also when a class has the same name",
        "create.shape.Circle(\"Dot\", 0, 0, 5)",
    ),
    Doc::method(
        "create.shape.Square",
        "create.shape.Square(name, x, y, width, height)",
        "a rectangle object",
        "create.shape.Square(\"Wall\", 0, -300, 600, 40)",
    ),
    Doc::method(
        "create.shape.Circle",
        "create.shape.Circle(name, x, y, radius)",
        "a circle object",
        "create.shape.Circle(\"Ball\", 0, 0, 25)",
    ),
    Doc::method(
        "create.shape.square",
        "create.shape.Square(name, x, y, width, height)",
        "a rectangle object (create.shape.square works too)",
        "create.shape.square(\"Wall\", 0, -300, 600, 40)",
    ),
    Doc::method(
        "create.shape.circle",
        "create.shape.Circle(name, x, y, radius)",
        "a circle object (create.shape.circle works too)",
        "create.shape.circle(\"Ball\", 0, 0, 25)",
    ),
    // ---- destroy and find --------------------------------------------------------------
    Doc::module(
        "destroy",
        "removes objects",
        "destroy.object(\"Coin\")",
        &["destroy.object", "destroy.class", "destroy.all"],
    ),
    Doc::function(
        "destroy.object",
        "destroy.object(name)",
        "the object with this name (or the object itself)",
        "destroy.object(self)",
    )
    .aliases(&["obj", "remove", "delete"]),
    Doc::function(
        "destroy.shape",
        "destroy.shape(shape)",
        "every object of this shape (\"Square\" or \"Circle\")",
        "destroy.shape(\"Circle\")",
    ),
    Doc::function(
        "destroy.class",
        "destroy.class(className)",
        "every object of this class",
        "destroy.class(\"Enemy\")",
    ),
    Doc::function(
        "destroy.all",
        "destroy.all()",
        "every object of the scene",
        "destroy.all()",
    ),
    Doc::module(
        "find",
        "looks up objects",
        "var score = find.object(\"Score\")",
        &["find.object", "find.objects", "find.class"],
    ),
    Doc::function(
        "find.object",
        "find.object(name)",
        "the object with this name, or nil",
        "var score = find.object(\"Score\")",
    )
    .aliases(&["obj", "get"]),
    Doc::function(
        "find.objects",
        "find.objects(name)",
        "a list of every object with this name, the oldest first (empty if none)",
        "for e in find.objects(\"Enemy\") do e.alpha = 50 end",
    )
    .notes(&[
        "the list is a snapshot: objects made later are not added to it",
        "one object of many: find.objects(\"Enemy\")[2], or short: Enemy[2] (0 is the oldest)",
        "a destroyed object stays in the list: skip it with if e.exists then",
    ])
    .aliases(&["objectsNamed", "byName", "named", "list"]),
    Doc::function(
        "find.objectAt",
        "find.objectAt(name, index)",
        "the object at this place of find.objects(name); Enemy[index] is the short form",
        "find.objectAt(\"Coin\", 0).x = 100",
    )
    .notes(&[
        "Enemy[2] is the short form of find.objectAt(\"Enemy\", 2); 0 is the oldest, -1 the newest",
        "count them with len(find.objects(\"Enemy\"))",
    ])
    .aliases(&["objectAtIndex", "nth", "at", "index"]),
    Doc::function(
        "find.class",
        "find.class(className)",
        "a list of every object of this class",
        "for e in find.class(\"Enemy\") do e.alpha = 50 end",
    )
    .aliases(&["all"]),
    // ---- load and save -----------------------------------------------------------------
    Doc::module(
        "load",
        "loads files and saved values",
        "Player.texture = load.texture(\"cat.png\")",
        &["load.texture", "load.font", "load.audio", "load.collision", "load.data"],
    ),
    Doc::function(
        "load.texture",
        "load.texture(path)",
        "a picture (PNG or JPEG)",
        "Player.texture = load.texture(\"cat.png\")",
    )
    .aliases(&["image", "picture", "sprite", "png"]),
    Doc::function(
        "load.collision",
        "load.collision(path)",
        "collision shapes (a .mcol file made in the Collision editor)",
        "Player.collision = load.collision(\"collisions/cat.mcol\")",
    )
    .notes(&[
        "make .mcol files in the Collision editor (menu → Collision editor)",
        "without a collision file, an object with a picture already collides by its picture's outline",
        "the file is read once per run: loading it for many objects is cheap",
    ])
    .aliases(&["collider", "hitbox", "shape", "physics", "mcol"]),
    Doc::function(
        "load.font",
        "load.font(path)",
        "a font (TTF or OTF)",
        "Score.font = load.font(\"fonts/pixel.ttf\")",
    )
    .notes(&[
        "the file is read at once: a missing or broken font is an error of this line",
        "without a font, texts use Noto Sans (Latin, Cyrillic and Greek letters)",
    ])
    .aliases(&["typeface", "ttf", "otf"]),
    Doc::function(
        "load.audio",
        "load.audio(name, path)",
        "a sound or music file (WAV, OGG or MP3) under a name",
        "load.audio(\"Jump\", \"sounds/jump.wav\")",
    )
    .notes(&[
        "the file is read at once: a missing or broken file is an error of this line",
        "then play it: audio.play(\"Jump\") or Jump.play",
    ])
    .aliases(&["sound", "music", "sfx", "wav", "mp3", "ogg"]),
    Doc::function(
        "load.data",
        "load.data(key, default = nil)",
        "a saved value, or the default",
        "var best = load.data(\"Record\", 0)",
    )
    .aliases(&["load", "get", "read", "saved"]),
    Doc::function(
        "load.scene",
        "load.scene(name)",
        "removed: use scene.switch or scene.preload",
        "scene.switch(\"Level2\")",
    ),
    Doc::module(
        "save",
        "keeps values between game starts",
        "save.data(\"Record\", score)",
        &["save.data", "save.delete", "save.all"],
    ),
    Doc::function(
        "save.data",
        "save.data(key, value)",
        "stores a value under the key",
        "save.data(\"Record\", score)",
    )
    .aliases(&["save", "set", "store", "write", "put"]),
    Doc::function(
        "save.delete",
        "save.delete(key)",
        "forgets a saved value",
        "save.delete(\"Record\")",
    )
    .aliases(&["remove"]),
    Doc::function(
        "save.all",
        "save.all()",
        "stores every global variable under its own name",
        "save.all()",
    ),
    // ---- scene and game ----------------------------------------------------------------
    Doc::module(
        "scene",
        "switches scenes",
        "scene.switch(\"Level2\")",
        &["scene.switch", "scene.reload", "scene.preload"],
    ),
    Doc::function(
        "scene.switch",
        "scene.switch(name)",
        "goes to another scene",
        "scene.switch(\"Level2\")",
    )
    .aliases(&["go", "change", "open", "goto", "set", "changeScene", "switchTo", "start"]),
    Doc::function(
        "scene.reload",
        "scene.reload()",
        "starts the current scene again",
        "scene.reload()",
    )
    .aliases(&["restart"]),
    Doc::function(
        "scene.preload",
        "scene.preload(name)",
        "prepares a scene so switching is fast",
        "scene.preload(\"Level2\")",
    )
    .notes(&["it only prepares: scene.switch(\"Level2\") goes there"])
    .aliases(&["prepare", "prefetch", "cache"]),
    Doc::function(
        "scene.unload",
        "scene.unload(name)",
        "forgets a prepared scene",
        "scene.unload(\"Level2\")",
    ),
    Doc::function(
        "scene.load",
        "scene.load(name)",
        "renamed: use scene.preload or scene.switch",
        "scene.preload(\"Level2\")",
    ),
    Doc::module(
        "game",
        "the whole game",
        "game.paused = true",
        &["game.paused", "game.restart", "game.exit"],
    ),
    Doc::property(
        "game.gravity",
        "game.gravity = percent",
        "world gravity; 100 = normal, 0 = none",
        "game.gravity = 50",
    ),
    Doc::property(
        "game.paused",
        "game.paused = true / false",
        "stops physics, update, smooth changes, wait and sounds",
        "game.paused = true",
    )
    .aliases(&["pause"]),
    Doc::property(
        "game.timeScale",
        "game.timeScale = factor",
        "slow motion below 1, fast above 1",
        "game.timeScale = 0.5",
    )
    .aliases(&["speed", "timescale"]),
    Doc::property(
        "game.fpsLimit",
        "game.fpsLimit = frames",
        "most frames per second (0 = no limit)",
        "game.fpsLimit = 60",
    )
    .aliases(&["fps"]),
    Doc::property(
        "game.multitouch",
        "game.multitouch = true / false",
        "false: the game sees only one finger",
        "game.multitouch = false",
    ),
    Doc::function(
        "game.restart",
        "game.restart()",
        "starts the game again from the main scene",
        "game.restart",
    )
    .notes(&["global variables start again; saved values stay"])
    .aliases(&["reset", "restartGame", "newGame"]),
    Doc::function("game.exit", "game.exit()", "closes the game", "game.exit")
        .aliases(&["quit", "close"]),
    // ---- screen, device, hardware ------------------------------------------------------
    Doc::module(
        "screen",
        "the visible game area",
        "var right = screen.width / 2",
        &["screen.width", "screen.height", "screen.orientation"],
    ),
    Doc::property(
        "screen.width",
        "screen.width",
        "width of the visible area in game pixels",
        "var right = screen.width / 2",
    )
    .notes(&["changes when an auto-orientation game turns with the phone: read it in update"]),
    Doc::property(
        "screen.height",
        "screen.height",
        "height of the visible area in game pixels",
        "var top = screen.height / 2",
    )
    .notes(&["changes when an auto-orientation game turns with the phone: read it in update"]),
    Doc::property(
        "screen.orientation",
        "screen.orientation",
        "\"portrait\" or \"landscape\": how the game is shown now",
        "if screen.orientation == \"portrait\" then print(\"tall\") end",
    )
    .notes(&[
        "a game set to Auto in the project settings follows the phone: the value changes when it turns",
        "never \"auto\"",
    ]),
    Doc::property(
        "screen.dpi",
        "screen.dpi",
        "dots per inch of the screen",
        "print(screen.dpi)",
    ),
    Doc::module(
        "device",
        "the phone (or computer)",
        "print(device.model)",
        &["device.model", "device.os", "device.osVersion"],
    ),
    Doc::property(
        "device.model",
        "device.model",
        "\"Pixel 7\"",
        "print(device.model)",
    ),
    Doc::property(
        "device.manufacturer",
        "device.manufacturer",
        "\"Google\"",
        "print(device.manufacturer)",
    ),
    Doc::property(
        "device.os",
        "device.os",
        "\"Android\" or \"Linux\"",
        "print(device.os)",
    ),
    Doc::property(
        "device.osVersion",
        "device.osVersion",
        "\"14\"",
        "print(device.osVersion)",
    )
    .aliases(&["version"]),
    Doc::module(
        "hardware",
        "the chips of the phone",
        "print(hardware.ram)",
        &["hardware.cpu", "hardware.gpu", "hardware.ram"],
    ),
    Doc::property(
        "hardware.cpu",
        "hardware.cpu",
        "the processor",
        "print(hardware.cpu)",
    ),
    Doc::property(
        "hardware.gpu",
        "hardware.gpu",
        "the graphics chip",
        "print(hardware.gpu)",
    ),
    Doc::property(
        "hardware.ram",
        "hardware.ram",
        "memory in MB",
        "print(hardware.ram)",
    )
    .aliases(&["memory"]),
    // ---- draw --------------------------------------------------------------------------
    Doc::module(
        "draw",
        "draws for one frame, inside func draw()",
        "func draw()\n    draw.rect(-100, 300, 200, 20, RGB(0, 255, 0))\nend",
        &["draw.rect", "draw.circle", "draw.line"],
    ),
    Doc::property(
        "draw.fixed",
        "draw.fixed = true / false",
        "true: the next drawings ignore the camera",
        "func draw()\n    draw.fixed = true\n    draw.rect(-100, 300, 200, 20)\nend",
    ),
    Doc::function(
        "draw.rect",
        "draw.rect(x, y, width, height, color = white)",
        "a filled rectangle; x, y is the top-left corner",
        "func draw()\n    draw.rect(-100, 300, 200, 20, RGB(0, 255, 0))\nend",
    )
    .aliases(&["rectangle", "square", "box"]),
    Doc::function(
        "draw.circle",
        "draw.circle(x, y, radius, color = white)",
        "a filled circle",
        "func draw()\n    draw.circle(0, 0, 10, RGB(255, 0, 0))\nend",
    ),
    Doc::function(
        "draw.line",
        "draw.line(x1, y1, x2, y2, width = 1, color = white)",
        "a line",
        "func draw()\n    draw.line(0, 0, 100, 100, 3, RGB(255, 255, 255))\nend",
    ),
    Doc::function(
        "draw.clear",
        "draw.clear()",
        "removed: drawings last one frame",
        "func draw() draw.circle(0, 0, 5) end",
    ),
    // ---- camera ------------------------------------------------------------------------
    Doc::module(
        "camera",
        "what part of the world is shown (also written Camera)",
        "camera.follow(\"Player\")",
        &["camera.follow", "camera.zoom", "camera.shake", "camera.reset"],
    ),
    Doc::property(
        "camera.x",
        "camera.x = x",
        "the camera center (stops following)",
        "camera.x = 500",
    ),
    Doc::property(
        "camera.y",
        "camera.y = y",
        "the camera center (stops following)",
        "camera.y = 300",
    ),
    Doc::property(
        "camera.zoom",
        "camera.zoom = factor",
        "1 = normal, 2 = everything twice as big",
        "camera.zoom = 1.5",
    )
    .aliases(&["scale", "zoomLevel"]),
    Doc::property(
        "camera.offset",
        "camera.offset = x, y",
        "shift from the followed object",
        "camera.offset = 0, -100",
    ),
    Doc::property(
        "camera.smooth",
        "camera.smooth = seconds",
        "how softly the camera follows (0 = at once)",
        "camera.smooth = 0.2",
    ),
    Doc::property(
        "camera.limit",
        "camera.limit.left = x (right, top, bottom)",
        "nothing beyond these lines is shown",
        "camera.limit.left = 0",
    ),
    Doc::function(
        "camera.shake",
        "camera.shake(magnitude, frequency, seconds)",
        "the whole view shakes for a while, fading out (fixed objects stay still)",
        "camera.shake(50, 5, 1)",
    )
    .notes(&[
        "magnitude in pixels, frequency = shakes per second, seconds = how long",
        "camera.shake(0, 0, 0) stops it; camera.x and camera.y do not change",
        "Camera.shake(...) is the same: Camera is another spelling of camera",
    ])
    .aliases(&["shakeScreen", "screenShake", "rumble", "vibrate"]),
    Doc::function(
        "camera.follow",
        "camera.follow(name)",
        "the camera follows the object",
        "camera.follow(\"Player\")",
    )
    .aliases(&["track", "target"]),
    Doc::function(
        "camera.stop",
        "camera.stop()",
        "stops following",
        "camera.stop",
    ),
    Doc::function(
        "camera.reset",
        "camera.reset()",
        "back to (0, 0), zoom 1, not following",
        "camera.reset",
    ),
    Doc::property(
        "CameraLimit.left",
        "camera.limit.left = x",
        "nothing left of this line is shown; nil = no limit",
        "camera.limit.left = 0",
    ),
    Doc::property(
        "CameraLimit.right",
        "camera.limit.right = x",
        "nothing right of this line is shown; nil = no limit",
        "camera.limit.right = 2000",
    ),
    Doc::property(
        "CameraLimit.top",
        "camera.limit.top = y",
        "nothing above this line is shown; nil = no limit",
        "camera.limit.top = 1000",
    ),
    Doc::property(
        "CameraLimit.bottom",
        "camera.limit.bottom = y",
        "nothing below this line is shown; nil = no limit",
        "camera.limit.bottom = -500",
    ),
    // ---- audio, touch ------------------------------------------------------------------
    Doc::module(
        "audio",
        "sounds and music by name",
        "audio.play(\"Jump\")",
        &["load.audio", "audio.play", "audio.volume"],
    ),
    Doc::function(
        "audio.play",
        "audio.play(nameOrPath, repeat = false)",
        "plays a sound loaded with load.audio, or a sound file",
        "audio.play(\"Jump\")",
    )
    .notes(&["audio.play(\"Music\", true) repeats forever; Music.stop ends it"])
    .aliases(&["start", "sound"]),
    Doc::property(
        "audio.volume",
        "audio.volume = percent",
        "volume of all sounds: 0 (silent) to 100 (full)",
        "audio.volume = 50",
    )
    .aliases(&["masterVolume", "vol", "loudness"]),
    Doc::method(
        "Sound.play",
        "sound.play(repeat = false)",
        "plays a copy of the sound (music starts again)",
        "Music.play(true)",
    )
    .notes(&["write audio.Jump.play when an object is also named Jump"])
    .aliases(&["start"]),
    Doc::method(
        "Sound.pause",
        "sound.pause()",
        "pauses every copy of the sound",
        "Music.pause",
    ),
    Doc::method(
        "Sound.resume",
        "sound.resume()",
        "goes on where pause stopped",
        "Music.resume",
    )
    .aliases(&["unpause", "continue"]),
    Doc::method(
        "Sound.stop",
        "sound.stop()",
        "stops every copy of the sound",
        "Music.stop",
    ),
    Doc::property(
        "Sound.volume",
        "sound.volume = percent",
        "0 (silent) to 100 (full), for every copy",
        "Music.volume = 80",
    )
    .notes(&["Music.volume.smooth = 0, 2 fades out in 2 seconds"])
    .aliases(&["vol", "loudness", "gain"]),
    Doc::module(
        "touch",
        "fingers on the screen",
        "if touch.pressed then print(touch.x, touch.y) end",
        &["touch.pressed", "touch.x", "touch.count"],
    ),
    Doc::property(
        "touch.x",
        "touch.x",
        "x of the first finger (world coordinates)",
        "Player.x = touch.x",
    ),
    Doc::property(
        "touch.y",
        "touch.y",
        "y of the first finger (world coordinates)",
        "Player.y = touch.y",
    ),
    Doc::property(
        "touch.pressed",
        "touch.pressed",
        "true while a finger is down",
        "if touch.pressed then move(5, 0) end",
    )
    .aliases(&["down", "isPressed", "touched", "pressing"]),
    Doc::property(
        "touch.id",
        "touch.id",
        "the id of the first finger, or nil",
        "print(touch.id)",
    ),
    Doc::property(
        "touch.count",
        "touch.count",
        "how many fingers are down",
        "if touch.count == 2 then camera.zoom = 2 end",
    ),
    Doc::property(
        "Touch.x",
        "touch[i].x",
        "x of this finger",
        "if touch.count > 0 then print(touch[0].x) end",
    ),
    Doc::property(
        "Touch.y",
        "touch[i].y",
        "y of this finger",
        "if touch.count > 0 then print(touch[0].y) end",
    ),
    Doc::property(
        "Touch.id",
        "touch[i].id",
        "the id of this finger",
        "if touch.count > 0 then print(touch[0].id) end",
    ),
    // ---- GameObject --------------------------------------------------------------------
    Doc::property(
        "GameObject.name",
        "obj.name",
        "the object's name",
        "print(self.name)",
    ),
    Doc::property(
        "GameObject.x",
        "obj.x = x",
        "center x in pixels; right is positive",
        "Player.x = 50",
    )
    .aliases(&["left", "posX"]),
    Doc::property(
        "GameObject.y",
        "obj.y = y",
        "center y in pixels; up is positive",
        "Player.y = 100",
    )
    .aliases(&["top", "posY"]),
    Doc::property(
        "GameObject.xy",
        "obj.xy = x, y",
        "the center as a pair",
        "Player.xy = 0, 200",
    )
    .aliases(&["position", "pos"]),
    Doc::property(
        "GameObject.rotation",
        "obj.rotation = degrees",
        "turn in degrees, clockwise",
        "Wheel.rotation += 90",
    )
    .aliases(&["angle", "rotate", "rot"]),
    Doc::property(
        "GameObject.scale",
        "obj.scale = factor",
        "multiplies the size; 1 = normal",
        "Coin.scale = 2",
    )
    .aliases(&["zoom"]),
    Doc::property(
        "GameObject.size",
        "obj.size = width, height",
        "width and height in pixels",
        "Wall.size = 100, 500",
    )
    .aliases(&["width", "height", "w", "h"]),
    Doc::property(
        "GameObject.alpha",
        "obj.alpha = percent",
        "0 = invisible, 100 = solid",
        "Button.alpha = 50",
    )
    .aliases(&["opacity", "transparency"]),
    Doc::property(
        "GameObject.color",
        "obj.color = r, g, b",
        "fill color of shapes, tint of pictures",
        "Player.color = 255, 0, 0",
    )
    .aliases(&["colour", "tint", "fill"]),
    Doc::property(
        "GameObject.texture",
        "obj.texture = load.texture(path)",
        "the picture",
        "Player.texture = load.texture(\"cat.png\")",
    )
    .aliases(&["image", "picture", "sprite", "skin"]),
    Doc::property(
        "GameObject.rounding",
        "obj.rounding = pixels",
        "rounds the corners",
        "Button.rounding = 20",
    )
    .aliases(&["radius", "corner", "corners"]),
    Doc::property(
        "GameObject.shape",
        "obj.shape = \"Square\" / \"Circle\" / nil",
        "the drawn shape",
        "Ball.shape = \"Circle\"",
    ),
    Doc::property(
        "GameObject.fixed",
        "obj.fixed = true / false",
        "true: stays on the screen and ignores the camera",
        "Score.fixed = true",
    )
    .aliases(&["ui", "hud"]),
    Doc::property(
        "GameObject.visible",
        "obj.visible = true / false",
        "false hides the object and its children: not drawn, no taps; physics and scripts go on",
        "Ghost.visible = false",
    )
    .notes(&[
        "alpha = 0 makes an object see-through, but it still takes taps",
        "inside a class: visible = false",
    ])
    .aliases(&["visibility", "shown", "isShown", "hidden", "isHidden"]),
    Doc::property(
        "GameObject.flipX",
        "obj.flipX = true / false",
        "true mirrors the picture left to right (also its animation frames)",
        "Player.flipX = true",
    )
    .notes(&[
        "only the object's own picture is mirrored, not its children; texts ignore it",
        "inside a class: flipX = dir < 0",
    ])
    .aliases(&["flip", "flipH", "flipped", "mirror", "mirrored", "mirrorX", "flipHorizontal", "flip_h", "flip_x", "flipx"]),
    Doc::property(
        "GameObject.collision",
        "obj.collision = load.collision(path)",
        "the collision shapes of a .mcol file (sets body.shape = \"collision\")",
        "Player.collision = load.collision(\"collisions/cat.mcol\")",
    )
    .notes(&[
        "obj.collision.flipX = true / false mirrors only the collision",
        "make .mcol files in the Collision editor (menu → Collision editor)",
        "without a collision file, an object with a picture already collides by its picture's outline",
        "nil: back to body.shape \"auto\"",
    ])
    .aliases(&["collider", "hitbox", "collisionShape", "colliders", "hitboxes", "mcol"]),
    Doc::property(
        "GameObject.type",
        "obj.type = dynamic / static / kinematic / nil",
        "the physics body type",
        "Player.type = dynamic",
    )
    .notes(&[
        "dynamic falls and collides, static never moves, kinematic is moved by code; nil = no physics",
        "inside a class body: type = dynamic",
    ])
    .aliases(&["physics", "bodyType", "physicsType"]),
    Doc::property(
        "GameObject.gravity",
        "obj.gravity = percent",
        "percent of the game's gravity; 100 = normal",
        "Balloon.gravity = -20",
    )
    .notes(&["0 floats, 300 falls three times as hard, below 0 rises"])
    .aliases(&["gravityScale", "gravity_scale", "weight"]),
    Doc::property(
        "GameObject.body",
        "obj.body.rounding / .shape / .canRotate / .sensor / .friction / .bounce",
        "physics body settings",
        "Player.body.canRotate = false",
    ),
    Doc::property(
        "GameObject.groundCheck",
        "obj.groundCheck.distance / .angle",
        "how isGrounded looks for ground",
        "Player.groundCheck.angle = 45",
    )
    .notes(&["distance: pixels below the object (default 2); angle: the steepest ground in degrees (default 45)"]),
    Doc::property(
        "GameObject.animation",
        "obj.animation.play(name, fps = 12, loop = true)",
        "plays a frame animation made with create.Animation",
        "Player.animation.play(\"CatRun\", 12, true)",
    )
    .notes(&["also: .stop, .pause, .resume, .speed, .loop, .name"])
    .aliases(&["anim", "animator", "sprite", "frames", "animations"]),
    // ---- the animation part (M12) ------------------------------------------------------
    Doc::method(
        "Animation.play",
        "obj.animation.play(name, fps = 12, loop = true)",
        "starts the animation at its first frame",
        "Player.animation.play(\"CatRun\", 12, true)",
    )
    .notes(&["make it first: create.Animation(\"CatRun\", \"cat1.png\", \"cat2.png\")"])
    .aliases(&["start", "run", "begin", "playAnimation"]),
    Doc::method(
        "Animation.stop",
        "obj.animation.stop()",
        "stops and shows the first frame",
        "Player.animation.stop",
    )
    .aliases(&["end", "halt", "reset"]),
    Doc::method(
        "Animation.pause",
        "obj.animation.pause()",
        "freezes on the current frame",
        "Player.animation.pause",
    )
    .aliases(&["freeze", "hold"]),
    Doc::method(
        "Animation.resume",
        "obj.animation.resume()",
        "goes on after pause",
        "Player.animation.resume",
    )
    .aliases(&["unpause", "continue", "unfreeze"]),
    Doc::property(
        "Animation.speed",
        "obj.animation.speed = framesPerSecond",
        "how fast the frames change (default 12)",
        "Player.animation.speed = 12",
    )
    .notes(&["0 freezes it; it can change smoothly: Player.animation.speed.smooth = 0, 1"])
    .aliases(&["fps", "rate", "frameRate", "framerate", "frameTime"]),
    Doc::property(
        "Animation.loop",
        "obj.animation.loop = true / false",
        "true: starts again after the last frame; false: stops on it",
        "Player.animation.loop = false",
    )
    .aliases(&["looping", "repeat", "loops", "isLooping"]),
    Doc::property(
        "Animation.name",
        "obj.animation.name",
        "the playing animation, or nil",
        "if Player.animation.name != \"CatRun\" then Player.animation.play(\"CatRun\") end",
    )
    .notes(&["nil after stop and after a play-once animation ended"])
    .aliases(&["current", "playing", "isPlaying", "currentAnimation"]),
    Doc::property(
        "GameObject.exists",
        "obj.exists",
        "true while the object is in the scene, false after it was destroyed",
        "for e in find.objects(\"Enemy\") do if e.exists then e.x += 5 end end",
    )
    .notes(&[
        "read only; any other use of a destroyed object is an error",
        "useful in loops over find.objects(\"Enemy\"), which keep destroyed objects",
    ])
    .aliases(&["isAlive", "alive", "isDestroyed", "destroyed", "isValid", "valid"]),
    Doc::property(
        "GameObject.isGrounded",
        "obj.isGrounded",
        "true while it stands on something",
        "if isGrounded then jump(500) end",
    )
    .notes(&[
        "it needs physics: type = dynamic, and a static floor below",
        "walls do not count: see obj.groundCheck.angle",
    ])
    .aliases(&[
        "grounded",
        "onGround",
        "isOnGround",
        "isOnFloor",
        "is_on_floor",
        "onFloor",
        "is_grounded",
        "isGround",
    ]),
    Doc::method(
        "GameObject.move",
        "obj.move(dx, dy)",
        "moves by dx, dy pixels and stops at walls",
        "Player.move(-5, 0)",
    )
    .notes(&[
        "obj.x = ... puts it somewhere at once (through walls); move(dx, dy) collides",
        "in hold() or physicsUpdate(dt) it runs 60 times a second: move(5, 0) is 300 px/s",
    ])
    .aliases(&["moveBy", "walk", "go", "translate", "moveAndSlide", "move_and_slide", "moveAndCollide"]),
    Doc::method(
        "GameObject.jump",
        "obj.jump(speed)",
        "jumps: sets the upward speed in pixels per second",
        "Player.jump(500)",
    )
    .notes(&[
        "only dynamic objects jump: Player.type = dynamic",
        "jump only from the ground: if Player.isGrounded then Player.jump(500) end",
    ])
    .aliases(&["hop", "leap"]),
    Doc::method(
        "GameObject.shake",
        "obj.shake(magnitude, frequency, seconds)",
        "shakes the picture of the object for a while, fading out",
        "Player.shake(10, 8, 0.5)",
    )
    .notes(&[
        "magnitude in pixels, frequency = shakes per second, seconds = how long",
        "Player.shake(0, 0, 0) stops it; a new shake replaces the running one",
        "only what is drawn moves: x, y, physics and touches stay; draw() drawings do not shake",
    ])
    .aliases(&["wobble", "vibrate", "jitter", "rumble"]),
    Doc::method(
        "GameObject.isTouching",
        "obj.isTouching(name)",
        "true while touching an object with that name",
        "if Player.isTouching(\"Spikes\") then scene.reload end",
    )
    .notes(&["by class: obj.isTouching.class(\"Platform\")"])
    .aliases(&["touching", "collides", "isColliding", "collidesWith", "isCollidingWith", "overlaps"]),
    Doc::method(
        "isTouching.class",
        "obj.isTouching.class(className)",
        "true while touching an object of that class",
        "if Player.isTouching.class(\"Enemy\") then print(\"ouch\") end",
    ),
    Doc::property(
        "Text.text",
        "obj.text = \"...\"",
        "the shown text (numbers too)",
        "Score.text = f\"Score: {score}\"",
    )
    .notes(&[
        "\\n starts a new line; obj.size is the measured size of the text",
        "any other value shows as str(value) does: Score.text = score",
    ])
    .aliases(&["edit", "value", "string", "label", "content"]),
    Doc::property(
        "Text.scale",
        "obj.scale = factor",
        "letter size: 1 = 32 px letters",
        "Score.scale = 2",
    )
    .aliases(&["zoom"]),
    Doc::property(
        "Text.color",
        "obj.color = r, g, b",
        "the letter color",
        "Score.color = 255, 255, 0",
    )
    .aliases(&["colour", "tint", "fill"]),
    Doc::property(
        "Text.font",
        "obj.font = load.font(path)",
        "the font (nil = Noto Sans)",
        "Score.font = load.font(\"pixel.ttf\")",
    )
    .notes(&["a font is a .ttf or .otf file of the project, loaded with load.font(path)"])
    .aliases(&["typeface", "fontFamily", "fontName"]),
    // ---- Joystick (docs/m15.1.md §8) ----------------------------------------------------
    Doc::property(
        "Joystick.type",
        "joystick.type = fixed / dynamic / following",
        "how the joystick moves: fixed is always shown at the center of its rectangle, \
         dynamic appears where the finger lands, following also follows a finger that goes \
         further than the radius",
        "Move.type = dynamic",
    )
    .notes(&[
        "bare words or in quotes: Move.type = \"dynamic\"",
        "an untouched dynamic or following joystick is hidden",
        "inside a class, fixed means the object's own fixed (true/false): write type = \
         \"fixed\" there",
        "a joystick has no physics body: static, kinematic and body.* do not apply",
    ])
    .aliases(&["mode", "kind", "style"]),
    Doc::property(
        "Joystick.radius",
        "joystick.radius = pixels",
        "how far the knob moves from the center; also the base circle's radius",
        "Move.radius = 120",
    )
    .aliases(&["range", "maxDistance", "travel"]),
    Doc::property(
        "Joystick.deadzone",
        "joystick.deadzone = pixels",
        "how far the finger moves from the center before the joystick counts (10)",
        "Move.deadzone = 5",
    )
    .notes(&["inside the deadzone strength is 0, direction is 0, 0 and angle is nil"])
    .aliases(&["deadZone", "threshold", "dead"]),
    Doc::property(
        "Joystick.strength",
        "joystick.strength",
        "how far it is pushed, a whole number: 0 (not pushed) to 100 (at the edge) (read only)",
        "var speed = 0\nif Move.strength == 100 then\n    speed = 7\nelif Move.strength > 0 then\n    \
         speed = 3\nend",
    )
    .notes(&["percent of the radius; past the edge it stays 100"])
    .aliases(&["power", "force", "magnitude", "amount", "distance", "value"]),
    Doc::property(
        "Joystick.direction",
        "joystick.direction.x, joystick.direction.y",
        "where it is pushed, each -1 to 1, already times the strength (read only)",
        "func update(dt)\n    Cat.move(Move.direction.x * 300 * dt, Move.direction.y * 300 * dt)\nend",
    )
    .notes(&[
        "right and up are positive, like all coordinates; a half push right gives 0.5, 0",
        "0, 0 inside the deadzone and when nobody holds it",
    ])
    .aliases(&["dir", "vector", "axis", "dx", "dy"]),
    Doc::property(
        "JoystickDirection.x",
        "joystick.direction.x",
        "-1 (left) to 1 (right), times the strength (read only)",
        "func update(dt)\n    Cat.x += Move.direction.x * 300 * dt\nend",
    ),
    Doc::property(
        "JoystickDirection.y",
        "joystick.direction.y",
        "-1 (down) to 1 (up), times the strength (read only)",
        "func update(dt)\n    Cat.y += Move.direction.y * 300 * dt\nend",
    ),
    Doc::property(
        "Joystick.angle",
        "joystick.angle",
        "where it is pushed in degrees clockwise: 0 = up, 90 = right, 180 = down (read only)",
        "if Move.strength > 0 then Arrow.rotation = Move.angle end",
    )
    .notes(&["nil inside the deadzone and when nobody holds it: check Move.strength > 0 first"])
    .aliases(&["heading", "degrees"]),
    Doc::property(
        "Joystick.active",
        "joystick.active",
        "true while a finger holds it (read only)",
        "if not Move.active then Cat.alpha = 50 end",
    )
    .aliases(&["pressed", "touched", "held", "isActive", "isPressed"]),
    Doc::property(
        "Joystick.knob",
        "joystick.knob.color, joystick.knob.texture, joystick.knob.size",
        "the knob, the circle under the finger",
        "Move.knob.color = RGB(255, 200, 0)",
    )
    .notes(&[
        "the joystick's own color, alpha and texture style the base",
        "Move.knob.texture = load.texture(\"knob.png\") shows a picture instead of a circle",
    ])
    .aliases(&["thumb", "handle", "stick", "dot"]),
    Doc::property(
        "JoystickKnob.color",
        "joystick.knob.color = RGB(r, g, b)",
        "fill color of the knob (white, 70 % alpha), tint of its picture",
        "Move.knob.color = RGBA(255, 255, 255, 90)",
    )
    .notes(&["set the whole color: Move.knob.color = RGB(255, 0, 0)"]),
    Doc::property(
        "JoystickKnob.texture",
        "joystick.knob.texture = load.texture(path)",
        "a picture for the knob instead of the circle (nil = the circle)",
        "Move.knob.texture = load.texture(\"knob.png\")",
    )
    .aliases(&["picture", "image", "sprite"]),
    Doc::property(
        "JoystickKnob.size",
        "joystick.knob.size = pixels",
        "the knob's diameter (the radius when not set, half the base)",
        "Move.knob.size = 80",
    )
    .aliases(&["radius", "diameter", "width"]),
    // ---- Scroll (docs/m15.1.md §6) ------------------------------------------------------
    Doc::property(
        "Scroll.objects",
        "scroll.objects = \"Name\", \"Name\", ...",
        "the objects inside the scroll, by name (or objects); replaces the list",
        "Shop.objects = \"Skin1\", \"Skin2\", \"Back\"",
    )
    .notes(&[
        "a name takes every object with it, also ones made later (clones in a loop join too)",
        "place them where they are when the scroll is at its start; their x and y keep \
         reading that place",
        "not allowed inside: another Scroll, a Joystick, and objects with a physics body (type)",
        "Shop.objects = nil empties it: the objects stay where they are on the screen",
    ])
    .aliases(&["children", "items", "content", "members", "add", "list"]),
    Doc::property(
        "Scroll.deadzone",
        "scroll.deadzone = pixels",
        "how far a finger moves before it scrolls instead of pressing (10)",
        "Shop.deadzone = 15",
    )
    .notes(&[
        "pressed runs at once; when the finger passes the deadzone the object gets released \
         with event.scrolled == true",
        "do the action in released: if not event.scrolled then ... end",
    ])
    .aliases(&["threshold", "slop", "touchSlop", "deadZone"]),
    Doc::property(
        "Scroll.direction",
        "scroll.direction = vertical / horizontal / both",
        "which way it scrolls (vertical)",
        "Shop.direction = horizontal",
    )
    .notes(&["bare words or in quotes: Shop.direction = \"horizontal\""])
    .aliases(&["orientation", "axis", "dir"]),
    Doc::property(
        "Scroll.momentum",
        "scroll.momentum = true / false",
        "true: a quick swipe keeps it moving and slowing down (fling)",
        "Shop.momentum = false",
    )
    .aliases(&["fling", "inertia", "kinetic"]),
    Doc::property(
        "Scroll.scroll",
        "scroll.scroll.x, scroll.scroll.y",
        "how far it is scrolled from the start, in pixels",
        "Shop.scroll.y = 0",
    )
    .notes(&["scroll.maxX and scroll.maxY: how far it can scroll"])
    .aliases(&["offset", "position", "scrollY", "scrollX", "scrollPosition"]),
    Doc::property(
        "ScrollPosition.x",
        "scroll.scroll.x = pixels",
        "pixels scrolled to the right from the start (0 to scroll.maxX)",
        "Gallery.scroll.x = 0",
    )
    .notes(&["Gallery.scroll.x.smooth = 0, 0.3 scrolls back smoothly"]),
    Doc::property(
        "ScrollPosition.y",
        "scroll.scroll.y = pixels",
        "pixels scrolled down from the start (0 to scroll.maxY)",
        "Shop.scroll.y = 0",
    )
    .notes(&[
        "Shop.scroll.y.smooth = 0, 0.3 scrolls back to the top smoothly",
        "a value past the end stops at the end",
    ]),
    Doc::property(
        "ScrollPosition.maxX",
        "scroll.scroll.maxX",
        "how far it can scroll to the right (read only; 0 when the content fits)",
        "print(Gallery.scroll.maxX)",
    ),
    Doc::property(
        "ScrollPosition.maxY",
        "scroll.scroll.maxY",
        "how far it can scroll down (read only; 0 when the content fits)",
        "if Shop.scroll.y == Shop.scroll.maxY then print(\"the end\") end",
    ),
    // ---- parts -------------------------------------------------------------------------
    Doc::property(
        "Texture.scale",
        "obj.texture.scale = factor",
        "picture size inside the object",
        "Player.texture.scale = 2",
    ),
    Doc::property(
        "Texture.rounding",
        "obj.texture.rounding = pixels",
        "rounds only the picture",
        "Avatar.texture.rounding = 50",
    ),
    Doc::property(
        "Texture.flipX",
        "obj.texture.flipX = true / false",
        "true mirrors only the picture (flipX mirrors the picture and the collision)",
        "Player.texture.flipX = true",
    )
    .notes(&[
        "for a picture drawn facing the other way; flipX still turns the object",
        "the outline body (body.shape \"auto\") follows it; a collision file does not: also set collision.flipX",
    ])
    .aliases(&["flipY", "flip", "mirror", "mirrored", "flipH", "flip_x", "flipx"]),
    Doc::property(
        "Collision.flipX",
        "obj.collision.flipX = true / false",
        "true mirrors only the collision (flipX mirrors the picture and the collision)",
        "Player.collision.flipX = true",
    )
    .notes(&["for a collision file drawn for the other side; flipX still turns the object"])
    .aliases(&["flipY", "flip", "mirror", "mirrored", "flipH", "flip_x", "flipx"]),
    Doc::property(
        "Collision.path",
        "obj.collision.path",
        "the path of the collision file (read only)",
        "print(Player.collision.path)",
    )
    .aliases(&["file", "fileName", "name"]),
    Doc::property(
        "Color.r",
        "obj.color.r = 0..255",
        "the red part",
        "Player.color.r -= 50",
    ),
    Doc::property(
        "Color.g",
        "obj.color.g = 0..255",
        "the green part",
        "Player.color.g = 0",
    ),
    Doc::property(
        "Color.b",
        "obj.color.b = 0..255",
        "the blue part",
        "Player.color.b = 255",
    ),
    Doc::property(
        "Color.a",
        "obj.color.a = 0..100",
        "the alpha part (0 = invisible)",
        "Player.color.a = 50",
    ),
    Doc::property(
        "Body.rounding",
        "obj.body.rounding = pixels",
        "rounds only the body",
        "Player.body.rounding = 10",
    )
    .notes(&["half the smaller side or more gives a capsule (or a circle)"]),
    Doc::property(
        "Body.shape",
        "obj.body.shape = \"auto\" / \"box\" / \"circle\" / \"texture\" / \"collision\" / nil",
        "the collision shape",
        "Ghost.body.shape = nil",
    )
    .notes(&[
        "\"auto\": the picture's outline (a rectangle without a picture, a circle for create.Circle); kinematic objects have none",
        "\"box\": a rectangle of the object's size, rounded by rounding; \"texture\": always the picture's outline",
        "\"collision\": the shapes of obj.collision = load.collision(path)",
        "nil: no collision at all",
    ])
    .aliases(&["collider", "hitbox"]),
    Doc::property(
        "Body.canRotate",
        "obj.body.canRotate = true / false",
        "false keeps a dynamic object upright",
        "Player.body.canRotate = false",
    )
    .aliases(&["fixedRotation", "freezeRotation", "lockRotation", "rotates"]),
    Doc::property(
        "Body.sensor",
        "obj.body.sensor = true / false",
        "true: the body touches but never pushes (collision events and isTouching, no bumping)",
        "Coin.body.sensor = true",
    )
    .notes(&[
        "for things to pick up or zones to enter: func collision(\"Cat\", \"Fish\") still runs once per touch",
        "a dynamic sensor still falls (gravity); it goes through the ground and walls, so remove it there",
        "nothing stands on a sensor (isGrounded) and move walks through it",
        "inside a class body: body.sensor = true",
    ])
    .aliases(&["isSensor", "trigger", "isTrigger"]),
    Doc::property(
        "Body.friction",
        "obj.body.friction = 0..200",
        "how much the body grips what it slides on, in percent",
        "Ground.body.friction = 0",
    )
    .notes(&[
        "0 = slippery ice, 60 = normal (the default), 100 = very grippy, up to 200",
        "two touching bodies grip by both: an ice floor (0) is slippery for everyone",
        "walking with move works with any friction: it never presses into walls",
    ])
    .aliases(&["grip", "slippery", "slipperiness"]),
    Doc::property(
        "Body.bounce",
        "obj.body.bounce = 0..100",
        "percent of the speed a body keeps when it bounces off something",
        "Ball.body.bounce = 80",
    )
    .notes(&[
        "0 = no bounce (the default), 80 = bounces back to about 64% of the height, 100 = bounces forever",
        "of two touching bodies, the bouncier one counts",
    ])
    .aliases(&["elasticity", "bouncy", "springy"]),
    Doc::property(
        "GroundCheck.distance",
        "obj.groundCheck.distance = pixels",
        "how far below to look for ground",
        "Player.groundCheck.distance = 4",
    ),
    Doc::property(
        "GroundCheck.angle",
        "obj.groundCheck.angle = degrees",
        "steepest ground that still counts",
        "Player.groundCheck.angle = 45",
    ),
    // ---- Camera objects ----------------------------------------------------------------
    Doc::property(
        "Camera.name",
        "cam.name",
        "the name of a Camera object (one made in a scene); the camera module is the \
         scene's camera",
        "print(find.object(\"Camera\"))",
    ),
    Doc::property(
        "Camera.x",
        "cam.x = x",
        "the camera center (like camera.x)",
        "camera.x = 0",
    ),
    Doc::property(
        "Camera.y",
        "cam.y = y",
        "the camera center (like camera.y)",
        "camera.y = 0",
    ),
    Doc::property(
        "Camera.zoom",
        "cam.zoom = factor",
        "1 = normal (like camera.zoom)",
        "camera.zoom = 2",
    ),
    Doc::property(
        "Camera.offset",
        "cam.offset = x, y",
        "shift from the followed object (like camera.offset)",
        "camera.offset = 0, -100",
    ),
    Doc::property(
        "Camera.smooth",
        "cam.smooth = seconds",
        "how softly it follows (like camera.smooth)",
        "camera.smooth = 0.2",
    ),
    Doc::property(
        "Camera.limit",
        "cam.limit.left = x (right, top, bottom)",
        "nothing beyond these lines is shown (like camera.limit)",
        "camera.limit.left = 0",
    ),
    // ---- events ------------------------------------------------------------------------
    Doc::property(
        "Event.object",
        "event.object",
        "the object of the event",
        "event.object.alpha = 50",
    ),
    Doc::property(
        "Event.other",
        "event.other",
        "the other object of a collision",
        "destroy.object(event.other)",
    ),
    Doc::property(
        "Event.touch",
        "event.touch",
        "the finger (x, y, id)",
        "print(event.touch.x)",
    ),
    Doc::property("Event.x", "event.x", "x of the finger", "print(event.x)"),
    Doc::property("Event.y", "event.y", "y of the finger", "print(event.y)"),
    Doc::property(
        "Event.id",
        "event.id",
        "id of the finger",
        "print(event.id)",
    ),
    Doc::property(
        "Event.type",
        "event.type",
        "\"down\", \"move\", \"up\" or \"key\" in input(event)",
        "if event.type == \"down\" then print(\"tap\") end",
    ),
    Doc::property(
        "Event.key",
        "event.key",
        "the key of a key event",
        "if event.key == \"space\" then jump(500) end",
    ),
    Doc::property(
        "Event.scrolled",
        "event.scrolled",
        "true in released when a scroll took the finger (it was a drag, not a tap)",
        "if not event.scrolled then print(\"tapped\") end",
    )
    .notes(&["use it in released: func released(\"Skin1\") ... if not event.scrolled then buy() end"])
    .aliases(&["dragged", "isScrolling", "cancelled", "canceled"]),
    Doc::handler(
        "handler.pressed",
        "func pressed(\"Name\") ... end",
        "a finger went down on the object",
        "func pressed(\"PlayButton\") scene.switch(\"Level1\") end",
    )
    .notes(&["inside a class: func pressed() ... end (this object was tapped)"]),
    Doc::handler(
        "handler.hold",
        "func hold(\"Name\") ... end",
        "60 times a second while a finger is on the object",
        "func hold(\"Left\") Player.move(-5, 0) end",
    )
    .notes(&["inside a class: func hold() ... end"]),
    Doc::handler(
        "handler.released",
        "func released(\"Name\") ... end",
        "the finger left the object",
        "func released(\"Jump\") Player.jump(500) end",
    )
    .notes(&["inside a class: func released() ... end"]),
    Doc::handler(
        "handler.collision",
        "func collision(\"A\", \"B\") ... end",
        "two objects started touching",
        "func collision(\"Player\", \"Coin\") destroy.object(event.other) end",
    )
    .notes(&[
        "by class: func collision.class(\"Player\", \"Enemy\") ... end",
        "inside a class: func collision(other) ... end (this object touched other)",
        "event.object is the first one, event.other the one it touched",
    ])
    .variants(&[
        "func collision(\"Coin\") ... end",
        "func collision.class(\"Enemy\") ... end",
    ]),
    Doc::handler(
        "handler.back",
        "func back() ... end",
        "the Android Back button (no name in quotes)",
        "func back() game.exit end",
    ),
    // ---- common mistakes (`murka_lang::DocKind::Mistake`) ------------------------------
    Doc::mistake(
        "mistake.GameObject.velocity",
        "obj.move(dx, dy)",
        "there is no speed to set: obj.move(dx, dy) moves with collisions, obj.jump(speed) jumps",
        "Player.move(5, 0)",
    )
    .notes(&["in hold() or physicsUpdate(dt) move(5, 0) is 300 pixels per second", "jump: Player.jump(500)"]),
    Doc::mistake(
        "mistake.GameObject.linearVelocity",
        "obj.move(dx, dy)",
        "there is no speed to set: obj.move(dx, dy) moves with collisions, obj.jump(speed) jumps",
        "Player.move(5, 0)",
    )
    .notes(&["in hold() or physicsUpdate(dt) move(5, 0) is 300 pixels per second", "jump: Player.jump(500)"]),
    Doc::mistake(
        "mistake.GameObject.linear_velocity",
        "obj.move(dx, dy)",
        "there is no speed to set: obj.move(dx, dy) moves with collisions, obj.jump(speed) jumps",
        "Player.move(5, 0)",
    )
    .notes(&["in hold() or physicsUpdate(dt) move(5, 0) is 300 pixels per second", "jump: Player.jump(500)"]),
    Doc::mistake(
        "mistake.GameObject.vel",
        "obj.move(dx, dy)",
        "there is no speed to set: obj.move(dx, dy) moves with collisions, obj.jump(speed) jumps",
        "Player.move(5, 0)",
    )
    .notes(&["in hold() or physicsUpdate(dt) move(5, 0) is 300 pixels per second", "jump: Player.jump(500)"]),
    Doc::mistake(
        "mistake.GameObject.setVelocity",
        "obj.move(dx, dy)",
        "there is no speed to set: obj.move(dx, dy) moves with collisions, obj.jump(speed) jumps",
        "Player.move(5, 0)",
    )
    .notes(&["in hold() or physicsUpdate(dt) move(5, 0) is 300 pixels per second", "jump: Player.jump(500)"]),
    Doc::mistake(
        "mistake.GameObject.setLinearVelocity",
        "obj.move(dx, dy)",
        "there is no speed to set: obj.move(dx, dy) moves with collisions, obj.jump(speed) jumps",
        "Player.move(5, 0)",
    )
    .notes(&["in hold() or physicsUpdate(dt) move(5, 0) is 300 pixels per second", "jump: Player.jump(500)"]),
    Doc::mistake(
        "mistake.GameObject.speedX",
        "obj.move(dx, dy)",
        "there is no speed to set: obj.move(dx, dy) moves with collisions, obj.jump(speed) jumps",
        "Player.move(5, 0)",
    )
    .notes(&["in hold() or physicsUpdate(dt) move(5, 0) is 300 pixels per second", "jump: Player.jump(500)"]),
    Doc::mistake(
        "mistake.GameObject.speedY",
        "obj.move(dx, dy)",
        "there is no speed to set: obj.move(dx, dy) moves with collisions, obj.jump(speed) jumps",
        "Player.move(5, 0)",
    )
    .notes(&["in hold() or physicsUpdate(dt) move(5, 0) is 300 pixels per second", "jump: Player.jump(500)"]),
    Doc::mistake(
        "mistake.GameObject.vx",
        "obj.move(dx, dy)",
        "there is no speed to set: obj.move(dx, dy) moves with collisions, obj.jump(speed) jumps",
        "Player.move(5, 0)",
    )
    .notes(&["in hold() or physicsUpdate(dt) move(5, 0) is 300 pixels per second", "jump: Player.jump(500)"]),
    Doc::mistake(
        "mistake.GameObject.vy",
        "obj.move(dx, dy)",
        "there is no speed to set: obj.move(dx, dy) moves with collisions, obj.jump(speed) jumps",
        "Player.move(5, 0)",
    )
    .notes(&["in hold() or physicsUpdate(dt) move(5, 0) is 300 pixels per second", "jump: Player.jump(500)"]),
    Doc::mistake(
        "mistake.GameObject.addForce",
        "obj.jump(speed)",
        "there are no forces: obj.move(dx, dy) moves with collisions, obj.jump(speed) pushes up",
        "Player.jump(500)",
    )
    .notes(&["to move sideways: Player.move(5, 0)"]),
    Doc::mistake(
        "mistake.GameObject.applyForce",
        "obj.jump(speed)",
        "there are no forces: obj.move(dx, dy) moves with collisions, obj.jump(speed) pushes up",
        "Player.jump(500)",
    )
    .notes(&["to move sideways: Player.move(5, 0)"]),
    Doc::mistake(
        "mistake.GameObject.applyCentralForce",
        "obj.jump(speed)",
        "there are no forces: obj.move(dx, dy) moves with collisions, obj.jump(speed) pushes up",
        "Player.jump(500)",
    )
    .notes(&["to move sideways: Player.move(5, 0)"]),
    Doc::mistake(
        "mistake.GameObject.applyImpulse",
        "obj.jump(speed)",
        "there are no forces: obj.move(dx, dy) moves with collisions, obj.jump(speed) pushes up",
        "Player.jump(500)",
    )
    .notes(&["to move sideways: Player.move(5, 0)"]),
    Doc::mistake(
        "mistake.GameObject.applyLinearImpulse",
        "obj.jump(speed)",
        "there are no forces: obj.move(dx, dy) moves with collisions, obj.jump(speed) pushes up",
        "Player.jump(500)",
    )
    .notes(&["to move sideways: Player.move(5, 0)"]),
    Doc::mistake(
        "mistake.GameObject.applyCentralImpulse",
        "obj.jump(speed)",
        "there are no forces: obj.move(dx, dy) moves with collisions, obj.jump(speed) pushes up",
        "Player.jump(500)",
    )
    .notes(&["to move sideways: Player.move(5, 0)"]),
    Doc::mistake(
        "mistake.GameObject.addImpulse",
        "obj.jump(speed)",
        "there are no forces: obj.move(dx, dy) moves with collisions, obj.jump(speed) pushes up",
        "Player.jump(500)",
    )
    .notes(&["to move sideways: Player.move(5, 0)"]),
    Doc::mistake(
        "mistake.GameObject.impulse",
        "obj.jump(speed)",
        "there are no forces: obj.move(dx, dy) moves with collisions, obj.jump(speed) pushes up",
        "Player.jump(500)",
    )
    .notes(&["to move sideways: Player.move(5, 0)"]),
    Doc::mistake(
        "mistake.GameObject.force",
        "obj.jump(speed)",
        "there are no forces: obj.move(dx, dy) moves with collisions, obj.jump(speed) pushes up",
        "Player.jump(500)",
    )
    .notes(&["to move sideways: Player.move(5, 0)"]),
    Doc::mistake(
        "mistake.GameObject.push",
        "obj.jump(speed)",
        "there are no forces: obj.move(dx, dy) moves with collisions, obj.jump(speed) pushes up",
        "Player.jump(500)",
    )
    .notes(&["to move sideways: Player.move(5, 0)"]),
    Doc::mistake(
        "mistake.GameObject.rigidbody",
        "obj.type = dynamic",
        "the physics body is the object's type: dynamic, static, kinematic or nil",
        "Player.type = dynamic",
    )
    .notes(&["the collision shape: obj.body.shape = \"auto\" (or \"box\", \"circle\", nil)"]),
    Doc::mistake(
        "mistake.GameObject.rigidBody",
        "obj.type = dynamic",
        "the physics body is the object's type: dynamic, static, kinematic or nil",
        "Player.type = dynamic",
    )
    .notes(&["the collision shape: obj.body.shape = \"auto\" (or \"box\", \"circle\", nil)"]),
    Doc::mistake(
        "mistake.GameObject.Rigidbody",
        "obj.type = dynamic",
        "the physics body is the object's type: dynamic, static, kinematic or nil",
        "Player.type = dynamic",
    )
    .notes(&["the collision shape: obj.body.shape = \"auto\" (or \"box\", \"circle\", nil)"]),
    Doc::mistake(
        "mistake.GameObject.RigidBody",
        "obj.type = dynamic",
        "the physics body is the object's type: dynamic, static, kinematic or nil",
        "Player.type = dynamic",
    )
    .notes(&["the collision shape: obj.body.shape = \"auto\" (or \"box\", \"circle\", nil)"]),
    Doc::mistake(
        "mistake.GameObject.rigidbody2d",
        "obj.type = dynamic",
        "the physics body is the object's type: dynamic, static, kinematic or nil",
        "Player.type = dynamic",
    )
    .notes(&["the collision shape: obj.body.shape = \"auto\" (or \"box\", \"circle\", nil)"]),
    Doc::mistake(
        "mistake.GameObject.Rigidbody2D",
        "obj.type = dynamic",
        "the physics body is the object's type: dynamic, static, kinematic or nil",
        "Player.type = dynamic",
    )
    .notes(&["the collision shape: obj.body.shape = \"auto\" (or \"box\", \"circle\", nil)"]),
    Doc::mistake(
        "mistake.GameObject.physicsBody",
        "obj.type = dynamic",
        "the physics body is the object's type: dynamic, static, kinematic or nil",
        "Player.type = dynamic",
    )
    .notes(&["the collision shape: obj.body.shape = \"auto\" (or \"box\", \"circle\", nil)"]),
    Doc::mistake(
        "mistake.GameObject.collider",
        "obj.type = dynamic",
        "the physics body is the object's type: dynamic, static, kinematic or nil",
        "Player.type = dynamic",
    )
    .notes(&["the collision shape: obj.body.shape = \"auto\" (or \"box\", \"circle\", nil)"]),
    Doc::mistake(
        "mistake.GameObject.addRigidbody",
        "obj.type = dynamic",
        "the physics body is the object's type: dynamic, static, kinematic or nil",
        "Player.type = dynamic",
    )
    .notes(&["the collision shape: obj.body.shape = \"auto\" (or \"box\", \"circle\", nil)"]),
    Doc::mistake(
        "mistake.GameObject.addBody",
        "obj.type = dynamic",
        "the physics body is the object's type: dynamic, static, kinematic or nil",
        "Player.type = dynamic",
    )
    .notes(&["the collision shape: obj.body.shape = \"auto\" (or \"box\", \"circle\", nil)"]),
    Doc::mistake(
        "mistake.GameObject.setBody",
        "obj.type = dynamic",
        "the physics body is the object's type: dynamic, static, kinematic or nil",
        "Player.type = dynamic",
    )
    .notes(&["the collision shape: obj.body.shape = \"auto\" (or \"box\", \"circle\", nil)"]),
    Doc::mistake(
        "mistake.GameObject.isKinematic",
        "obj.type = dynamic",
        "the physics body is the object's type: dynamic, static, kinematic or nil",
        "Player.type = dynamic",
    )
    .notes(&["the collision shape: obj.body.shape = \"auto\" (or \"box\", \"circle\", nil)"]),
    Doc::mistake(
        "mistake.GameObject.isStatic",
        "obj.type = dynamic",
        "the physics body is the object's type: dynamic, static, kinematic or nil",
        "Player.type = dynamic",
    )
    .notes(&["the collision shape: obj.body.shape = \"auto\" (or \"box\", \"circle\", nil)"]),
    Doc::mistake(
        "mistake.GameObject.isDynamic",
        "obj.type = dynamic",
        "the physics body is the object's type: dynamic, static, kinematic or nil",
        "Player.type = dynamic",
    )
    .notes(&["the collision shape: obj.body.shape = \"auto\" (or \"box\", \"circle\", nil)"]),
    Doc::mistake(
        "mistake.GameObject.bodyType",
        "obj.type = dynamic",
        "the physics body is the object's type: dynamic, static, kinematic or nil",
        "Player.type = dynamic",
    )
    .notes(&["the collision shape: obj.body.shape = \"auto\" (or \"box\", \"circle\", nil)"]),
    Doc::mistake(
        "mistake.GameObject.physicsMaterial",
        "obj.body.friction = 0..200",
        "a body's material is obj.body.friction (0 = ice, 60 = normal, 100 = grippy) and obj.body.bounce (0..100)",
        "Ground.body.friction = 0",
    ),
    Doc::mistake(
        "mistake.GameObject.material",
        "obj.body.friction = 0..200",
        "a body's material is obj.body.friction (0 = ice, 60 = normal, 100 = grippy) and obj.body.bounce (0..100)",
        "Ground.body.friction = 0",
    ),
    Doc::mistake(
        "mistake.GameObject.friction",
        "obj.body.friction = 0..200",
        "a body's material is obj.body.friction (0 = ice, 60 = normal, 100 = grippy) and obj.body.bounce (0..100)",
        "Ground.body.friction = 0",
    ),
    Doc::mistake(
        "mistake.GameObject.restitution",
        "obj.body.bounce = 0..100",
        "how bouncy a body is is obj.body.bounce in percent: 0 = no bounce, 100 = bounces forever",
        "Ball.body.bounce = 80",
    ),
    Doc::mistake(
        "mistake.GameObject.bounciness",
        "obj.body.bounce = 0..100",
        "how bouncy a body is is obj.body.bounce in percent: 0 = no bounce, 100 = bounces forever",
        "Ball.body.bounce = 80",
    ),
    Doc::mistake(
        "mistake.GameObject.bounce",
        "obj.body.bounce = 0..100",
        "how bouncy a body is is obj.body.bounce in percent: 0 = no bounce, 100 = bounces forever",
        "Ball.body.bounce = 80",
    ),
    Doc::mistake(
        "mistake.Body.collision",
        "obj.collision = load.collision(path)",
        "a collision file belongs to the object, not to its body: did you mean 'collision'? write obj.collision",
        "Player.collision = load.collision(\"collisions/cat.mcol\")",
    ),
    Doc::mistake(
        "mistake.Body.physicsMaterial",
        "obj.body.friction = 0..200",
        "a body's material is obj.body.friction (0 = ice, 60 = normal, 100 = grippy) and obj.body.bounce (0..100)",
        "Ground.body.friction = 0",
    ),
    Doc::mistake(
        "mistake.Body.material",
        "obj.body.friction = 0..200",
        "a body's material is obj.body.friction (0 = ice, 60 = normal, 100 = grippy) and obj.body.bounce (0..100)",
        "Ground.body.friction = 0",
    ),
    Doc::mistake(
        "mistake.Body.restitution",
        "obj.body.bounce = 0..100",
        "how bouncy a body is is obj.body.bounce in percent: 0 = no bounce, 100 = bounces forever",
        "Ball.body.bounce = 80",
    ),
    Doc::mistake(
        "mistake.Body.bounciness",
        "obj.body.bounce = 0..100",
        "how bouncy a body is is obj.body.bounce in percent: 0 = no bounce, 100 = bounces forever",
        "Ball.body.bounce = 80",
    ),
    Doc::mistake(
        "mistake.GameObject.gravityScale",
        "obj.gravity = percent",
        "the gravity of one object is obj.gravity in percent: 100 = normal, 0 = floats",
        "Balloon.gravity = 0",
    ),
    Doc::mistake(
        "mistake.GameObject.gravity_scale",
        "obj.gravity = percent",
        "the gravity of one object is obj.gravity in percent: 100 = normal, 0 = floats",
        "Balloon.gravity = 0",
    ),
    Doc::mistake(
        "mistake.GameObject.setGravityScale",
        "obj.gravity = percent",
        "the gravity of one object is obj.gravity in percent: 100 = normal, 0 = floats",
        "Balloon.gravity = 0",
    ),
    Doc::mistake(
        "mistake.GameObject.useGravity",
        "obj.gravity = percent",
        "the gravity of one object is obj.gravity in percent: 100 = normal, 0 = floats",
        "Balloon.gravity = 0",
    ),
    Doc::mistake(
        "mistake.GameObject.sensor",
        "obj.body.sensor = true",
        "a body that touches but does not push is obj.body.sensor = true",
        "Coin.body.sensor = true",
    ),
    Doc::mistake(
        "mistake.GameObject.isSensor",
        "obj.body.sensor = true",
        "a body that touches but does not push is obj.body.sensor = true",
        "Coin.body.sensor = true",
    ),
    Doc::mistake(
        "mistake.GameObject.isTrigger",
        "obj.body.sensor = true",
        "a body that touches but does not push is obj.body.sensor = true",
        "Coin.body.sensor = true",
    ),
    Doc::mistake(
        "mistake.GameObject.trigger",
        "obj.body.sensor = true",
        "a body that touches but does not push is obj.body.sensor = true",
        "Coin.body.sensor = true",
    ),
    Doc::mistake(
        "mistake.GameObject.fixedRotation",
        "obj.body.canRotate = false",
        "to keep an object upright write obj.body.canRotate = false",
        "Player.body.canRotate = false",
    ),
    Doc::mistake(
        "mistake.GameObject.freezeRotation",
        "obj.body.canRotate = false",
        "to keep an object upright write obj.body.canRotate = false",
        "Player.body.canRotate = false",
    ),
    Doc::mistake(
        "mistake.GameObject.lockRotation",
        "obj.body.canRotate = false",
        "to keep an object upright write obj.body.canRotate = false",
        "Player.body.canRotate = false",
    ),
    Doc::mistake(
        "mistake.GameObject.setFixedRotation",
        "obj.body.canRotate = false",
        "to keep an object upright write obj.body.canRotate = false",
        "Player.body.canRotate = false",
    ),
    Doc::mistake(
        "mistake.GameObject.isOnFloor",
        "obj.isGrounded",
        "standing on something is obj.isGrounded",
        "if Player.isGrounded then Player.jump(500) end",
    ),
    Doc::mistake(
        "mistake.GameObject.is_on_floor",
        "obj.isGrounded",
        "standing on something is obj.isGrounded",
        "if Player.isGrounded then Player.jump(500) end",
    ),
    Doc::mistake(
        "mistake.GameObject.onFloor",
        "obj.isGrounded",
        "standing on something is obj.isGrounded",
        "if Player.isGrounded then Player.jump(500) end",
    ),
    Doc::mistake(
        "mistake.GameObject.isOnGround",
        "obj.isGrounded",
        "standing on something is obj.isGrounded",
        "if Player.isGrounded then Player.jump(500) end",
    ),
    Doc::mistake(
        "mistake.GameObject.is_grounded",
        "obj.isGrounded",
        "standing on something is obj.isGrounded",
        "if Player.isGrounded then Player.jump(500) end",
    ),
    Doc::mistake(
        "mistake.GameObject.grounded",
        "obj.isGrounded",
        "standing on something is obj.isGrounded",
        "if Player.isGrounded then Player.jump(500) end",
    ),
    Doc::mistake(
        "mistake.GameObject.collidesWith",
        "obj.isTouching(name)",
        "touching another object is obj.isTouching(name)",
        "if Player.isTouching(\"Spikes\") then scene.reload end",
    )
    .notes(&["by class: obj.isTouching.class(\"Platform\")"]),
    Doc::mistake(
        "mistake.GameObject.isCollidingWith",
        "obj.isTouching(name)",
        "touching another object is obj.isTouching(name)",
        "if Player.isTouching(\"Spikes\") then scene.reload end",
    )
    .notes(&["by class: obj.isTouching.class(\"Platform\")"]),
    Doc::mistake(
        "mistake.GameObject.isColliding",
        "obj.isTouching(name)",
        "touching another object is obj.isTouching(name)",
        "if Player.isTouching(\"Spikes\") then scene.reload end",
    )
    .notes(&["by class: obj.isTouching.class(\"Platform\")"]),
    Doc::mistake(
        "mistake.GameObject.overlaps",
        "obj.isTouching(name)",
        "touching another object is obj.isTouching(name)",
        "if Player.isTouching(\"Spikes\") then scene.reload end",
    )
    .notes(&["by class: obj.isTouching.class(\"Platform\")"]),
    Doc::mistake(
        "mistake.GameObject.touches",
        "obj.isTouching(name)",
        "touching another object is obj.isTouching(name)",
        "if Player.isTouching(\"Spikes\") then scene.reload end",
    )
    .notes(&["by class: obj.isTouching.class(\"Platform\")"]),
    Doc::mistake(
        "mistake.GameObject.hitTest",
        "obj.isTouching(name)",
        "touching another object is obj.isTouching(name)",
        "if Player.isTouching(\"Spikes\") then scene.reload end",
    )
    .notes(&["by class: obj.isTouching.class(\"Platform\")"]),
    Doc::mistake(
        "mistake.name.addForce",
        "obj.jump(speed)",
        "there are no forces: obj.move(dx, dy) moves with collisions, obj.jump(speed) pushes up",
        "Player.jump(500)",
    )
    .notes(&["inside a class: jump(500), move(5, 0)"]),
    Doc::mistake(
        "mistake.name.applyForce",
        "obj.jump(speed)",
        "there are no forces: obj.move(dx, dy) moves with collisions, obj.jump(speed) pushes up",
        "Player.jump(500)",
    )
    .notes(&["inside a class: jump(500), move(5, 0)"]),
    Doc::mistake(
        "mistake.name.applyImpulse",
        "obj.jump(speed)",
        "there are no forces: obj.move(dx, dy) moves with collisions, obj.jump(speed) pushes up",
        "Player.jump(500)",
    )
    .notes(&["inside a class: jump(500), move(5, 0)"]),
    Doc::mistake(
        "mistake.name.applyLinearImpulse",
        "obj.jump(speed)",
        "there are no forces: obj.move(dx, dy) moves with collisions, obj.jump(speed) pushes up",
        "Player.jump(500)",
    )
    .notes(&["inside a class: jump(500), move(5, 0)"]),
    Doc::mistake(
        "mistake.name.setVelocity",
        "obj.jump(speed)",
        "there are no forces: obj.move(dx, dy) moves with collisions, obj.jump(speed) pushes up",
        "Player.jump(500)",
    )
    .notes(&["inside a class: jump(500), move(5, 0)"]),
    Doc::mistake(
        "mistake.name.impulse",
        "obj.jump(speed)",
        "there are no forces: obj.move(dx, dy) moves with collisions, obj.jump(speed) pushes up",
        "Player.jump(500)",
    )
    .notes(&["inside a class: jump(500), move(5, 0)"]),
    Doc::mistake(
        "mistake.name.is_on_floor",
        "isGrounded",
        "standing on something is isGrounded (obj.isGrounded outside the class)",
        "if isGrounded then jump(500) end",
    ),
    Doc::mistake(
        "mistake.name.isOnFloor",
        "isGrounded",
        "standing on something is isGrounded (obj.isGrounded outside the class)",
        "if isGrounded then jump(500) end",
    ),
    Doc::mistake(
        "mistake.name.is_grounded",
        "isGrounded",
        "standing on something is isGrounded (obj.isGrounded outside the class)",
        "if isGrounded then jump(500) end",
    ),
    Doc::mistake(
        "mistake.name.onFloor",
        "isGrounded",
        "standing on something is isGrounded (obj.isGrounded outside the class)",
        "if isGrounded then jump(500) end",
    ),
    Doc::mistake(
        "mistake.name.move_and_slide",
        "move(dx, dy)",
        "moving with collisions is move(dx, dy) (obj.move(dx, dy) outside the class)",
        "move(5, 0)",
    ),
    Doc::mistake(
        "mistake.name.moveAndSlide",
        "move(dx, dy)",
        "moving with collisions is move(dx, dy) (obj.move(dx, dy) outside the class)",
        "move(5, 0)",
    ),
    Doc::mistake(
        "mistake.name.moveAndCollide",
        "move(dx, dy)",
        "moving with collisions is move(dx, dy) (obj.move(dx, dy) outside the class)",
        "move(5, 0)",
    ),
    Doc::mistake(
        "mistake.name.move_and_collide",
        "move(dx, dy)",
        "moving with collisions is move(dx, dy) (obj.move(dx, dy) outside the class)",
        "move(5, 0)",
    ),
    Doc::mistake(
        "mistake.name.Rigidbody2D",
        "obj.type = dynamic",
        "the physics body is the object's type: dynamic, static, kinematic or nil",
        "Player.type = dynamic",
    ),
    Doc::mistake(
        "mistake.name.RigidBody2D",
        "obj.type = dynamic",
        "the physics body is the object's type: dynamic, static, kinematic or nil",
        "Player.type = dynamic",
    ),
    Doc::mistake(
        "mistake.name.Physics",
        "game.gravity = percent",
        "physics settings are game.gravity and the objects' type",
        "game.gravity = 50",
    ),
    Doc::mistake(
        "mistake.handler.onCollisionEnter",
        "func collision(\"Name\") ... end",
        "this engine's event is collision",
        "func collision(\"Player\", \"Coin\") destroy.object(event.other) end",
    )
    .notes(&["inside a class: func collision(other) ... end"]),
    Doc::mistake(
        "mistake.handler.OnCollisionEnter",
        "func collision(\"Name\") ... end",
        "this engine's event is collision",
        "func collision(\"Player\", \"Coin\") destroy.object(event.other) end",
    )
    .notes(&["inside a class: func collision(other) ... end"]),
    Doc::mistake(
        "mistake.handler.onCollisionEnter2D",
        "func collision(\"Name\") ... end",
        "this engine's event is collision",
        "func collision(\"Player\", \"Coin\") destroy.object(event.other) end",
    )
    .notes(&["inside a class: func collision(other) ... end"]),
    Doc::mistake(
        "mistake.handler.OnCollisionEnter2D",
        "func collision(\"Name\") ... end",
        "this engine's event is collision",
        "func collision(\"Player\", \"Coin\") destroy.object(event.other) end",
    )
    .notes(&["inside a class: func collision(other) ... end"]),
    Doc::mistake(
        "mistake.handler.onCollision",
        "func collision(\"Name\") ... end",
        "this engine's event is collision",
        "func collision(\"Player\", \"Coin\") destroy.object(event.other) end",
    )
    .notes(&["inside a class: func collision(other) ... end"]),
    Doc::mistake(
        "mistake.handler.OnCollision",
        "func collision(\"Name\") ... end",
        "this engine's event is collision",
        "func collision(\"Player\", \"Coin\") destroy.object(event.other) end",
    )
    .notes(&["inside a class: func collision(other) ... end"]),
    Doc::mistake(
        "mistake.handler.onTriggerEnter",
        "func collision(\"Name\") ... end",
        "this engine's event is collision",
        "func collision(\"Player\", \"Coin\") destroy.object(event.other) end",
    )
    .notes(&["inside a class: func collision(other) ... end"]),
    Doc::mistake(
        "mistake.handler.OnTriggerEnter",
        "func collision(\"Name\") ... end",
        "this engine's event is collision",
        "func collision(\"Player\", \"Coin\") destroy.object(event.other) end",
    )
    .notes(&["inside a class: func collision(other) ... end"]),
    Doc::mistake(
        "mistake.handler.OnTriggerEnter2D",
        "func collision(\"Name\") ... end",
        "this engine's event is collision",
        "func collision(\"Player\", \"Coin\") destroy.object(event.other) end",
    )
    .notes(&["inside a class: func collision(other) ... end"]),
    Doc::mistake(
        "mistake.handler.beginContact",
        "func collision(\"Name\") ... end",
        "this engine's event is collision",
        "func collision(\"Player\", \"Coin\") destroy.object(event.other) end",
    )
    .notes(&["inside a class: func collision(other) ... end"]),
    Doc::mistake(
        "mistake.handler.BeginContact",
        "func collision(\"Name\") ... end",
        "this engine's event is collision",
        "func collision(\"Player\", \"Coin\") destroy.object(event.other) end",
    )
    .notes(&["inside a class: func collision(other) ... end"]),
    Doc::mistake(
        "mistake.handler.onBeginContact",
        "func collision(\"Name\") ... end",
        "this engine's event is collision",
        "func collision(\"Player\", \"Coin\") destroy.object(event.other) end",
    )
    .notes(&["inside a class: func collision(other) ... end"]),
    Doc::mistake(
        "mistake.handler.onContact",
        "func collision(\"Name\") ... end",
        "this engine's event is collision",
        "func collision(\"Player\", \"Coin\") destroy.object(event.other) end",
    )
    .notes(&["inside a class: func collision(other) ... end"]),
    Doc::mistake(
        "mistake.handler.onCollide",
        "func collision(\"Name\") ... end",
        "this engine's event is collision",
        "func collision(\"Player\", \"Coin\") destroy.object(event.other) end",
    )
    .notes(&["inside a class: func collision(other) ... end"]),
    Doc::mistake(
        "mistake.handler.collide",
        "func collision(\"Name\") ... end",
        "this engine's event is collision",
        "func collision(\"Player\", \"Coin\") destroy.object(event.other) end",
    )
    .notes(&["inside a class: func collision(other) ... end"]),
    Doc::mistake(
        "mistake.handler.collisionEnter",
        "func collision(\"Name\") ... end",
        "this engine's event is collision",
        "func collision(\"Player\", \"Coin\") destroy.object(event.other) end",
    )
    .notes(&["inside a class: func collision(other) ... end"]),
    Doc::mistake(
        "mistake.handler.bodyEntered",
        "func collision(\"Name\") ... end",
        "this engine's event is collision",
        "func collision(\"Player\", \"Coin\") destroy.object(event.other) end",
    )
    .notes(&["inside a class: func collision(other) ... end"]),
    Doc::mistake(
        "mistake.handler._on_body_entered",
        "func collision(\"Name\") ... end",
        "this engine's event is collision",
        "func collision(\"Player\", \"Coin\") destroy.object(event.other) end",
    )
    .notes(&["inside a class: func collision(other) ... end"]),
    Doc::mistake(
        "mistake.handler.on_body_entered",
        "func collision(\"Name\") ... end",
        "this engine's event is collision",
        "func collision(\"Player\", \"Coin\") destroy.object(event.other) end",
    )
    .notes(&["inside a class: func collision(other) ... end"]),
    Doc::mistake(
        "mistake.handler.onClick",
        "func pressed(\"Name\") ... end",
        "this engine's event for a tap is pressed",
        "func pressed(\"PlayButton\") scene.switch(\"Level1\") end",
    ),
    Doc::mistake(
        "mistake.handler.OnClick",
        "func pressed(\"Name\") ... end",
        "this engine's event for a tap is pressed",
        "func pressed(\"PlayButton\") scene.switch(\"Level1\") end",
    ),
    Doc::mistake(
        "mistake.handler.onTap",
        "func pressed(\"Name\") ... end",
        "this engine's event for a tap is pressed",
        "func pressed(\"PlayButton\") scene.switch(\"Level1\") end",
    ),
    Doc::mistake(
        "mistake.handler.onTouch",
        "func pressed(\"Name\") ... end",
        "this engine's event for a tap is pressed",
        "func pressed(\"PlayButton\") scene.switch(\"Level1\") end",
    ),
    Doc::mistake(
        "mistake.handler.click",
        "func pressed(\"Name\") ... end",
        "this engine's event for a tap is pressed",
        "func pressed(\"PlayButton\") scene.switch(\"Level1\") end",
    ),
    Doc::mistake(
        "mistake.handler.tap",
        "func pressed(\"Name\") ... end",
        "this engine's event for a tap is pressed",
        "func pressed(\"PlayButton\") scene.switch(\"Level1\") end",
    ),
    Doc::mistake(
        "mistake.handler.onMouseDown",
        "func pressed(\"Name\") ... end",
        "this engine's event for a tap is pressed",
        "func pressed(\"PlayButton\") scene.switch(\"Level1\") end",
    ),
    Doc::mistake(
        "mistake.handler.OnMouseDown",
        "func pressed(\"Name\") ... end",
        "this engine's event for a tap is pressed",
        "func pressed(\"PlayButton\") scene.switch(\"Level1\") end",
    ),
    Doc::mistake(
        "mistake.GameObject.font",
        "create.Text(name, x, y, scale, color, text)",
        "only Text objects have a font: make one with create.Text(...), then set its font",
        "create.Text(\"Title\", 0, 200, 2, RGB(255, 255, 255), \"My Game\").font = load.font(\"fonts/pixel.ttf\")",
    ),
    Doc::mistake(
        "mistake.GameObject.text",
        "create.Text(name, x, y, scale, color, text)",
        "only Text objects show a text: make one with create.Text(...)",
        "create.Text(\"Score\", 0, 300, 1, RGB(255, 255, 255), \"Score: 0\")",
    ),
    Doc::mistake(
        "mistake.Text.fontSize",
        "obj.scale = factor",
        "the letter size of a text is its scale: 1 = 32 px letters, 2 = 64 px",
        "Score.scale = 2",
    )
    .notes(&[TEXT_SIZE_NOTE]),
    Doc::mistake(
        "mistake.Text.font_size",
        "obj.scale = factor",
        "the letter size of a text is its scale: 1 = 32 px letters, 2 = 64 px",
        "Score.scale = 2",
    )
    .notes(&[TEXT_SIZE_NOTE]),
    Doc::mistake(
        "mistake.Text.fontsize",
        "obj.scale = factor",
        "the letter size of a text is its scale: 1 = 32 px letters, 2 = 64 px",
        "Score.scale = 2",
    )
    .notes(&[TEXT_SIZE_NOTE]),
    Doc::mistake(
        "mistake.Text.textSize",
        "obj.scale = factor",
        "the letter size of a text is its scale: 1 = 32 px letters, 2 = 64 px",
        "Score.scale = 2",
    )
    .notes(&[TEXT_SIZE_NOTE]),
    Doc::mistake(
        "mistake.Text.text_size",
        "obj.scale = factor",
        "the letter size of a text is its scale: 1 = 32 px letters, 2 = 64 px",
        "Score.scale = 2",
    )
    .notes(&[TEXT_SIZE_NOTE]),
    Doc::mistake(
        "mistake.Text.textScale",
        "obj.scale = factor",
        "the letter size of a text is its scale: 1 = 32 px letters, 2 = 64 px",
        "Score.scale = 2",
    )
    .notes(&[TEXT_SIZE_NOTE]),
    Doc::mistake(
        "mistake.Text.fontScale",
        "obj.scale = factor",
        "the letter size of a text is its scale: 1 = 32 px letters, 2 = 64 px",
        "Score.scale = 2",
    )
    .notes(&[TEXT_SIZE_NOTE]),
    Doc::mistake(
        "mistake.Text.letterSize",
        "obj.scale = factor",
        "the letter size of a text is its scale: 1 = 32 px letters, 2 = 64 px",
        "Score.scale = 2",
    )
    .notes(&[TEXT_SIZE_NOTE]),
    Doc::mistake(
        "mistake.Text.textColor",
        "obj.color = r, g, b",
        "the letter color of a text is its color",
        "Score.color = 255, 255, 0",
    ),
    Doc::mistake(
        "mistake.Text.text_color",
        "obj.color = r, g, b",
        "the letter color of a text is its color",
        "Score.color = 255, 255, 0",
    ),
    Doc::mistake(
        "mistake.Text.fontColor",
        "obj.color = r, g, b",
        "the letter color of a text is its color",
        "Score.color = 255, 255, 0",
    ),
    Doc::mistake(
        "mistake.Text.font_color",
        "obj.color = r, g, b",
        "the letter color of a text is its color",
        "Score.color = 255, 255, 0",
    ),
    Doc::mistake(
        "mistake.GameObject.destroy",
        "destroy.object(obj)",
        "objects are removed with destroy.object(obj) or destroy.object(\"Name\")",
        "destroy.object(\"Coin\")",
    ),
    Doc::mistake(
        "mistake.GameObject.remove",
        "destroy.object(obj)",
        "objects are removed with destroy.object(obj) or destroy.object(\"Name\")",
        "destroy.object(\"Coin\")",
    ),
    Doc::mistake(
        "mistake.GameObject.delete",
        "destroy.object(obj)",
        "objects are removed with destroy.object(obj) or destroy.object(\"Name\")",
        "destroy.object(\"Coin\")",
    ),
    Doc::mistake(
        "mistake.GameObject.kill",
        "destroy.object(obj)",
        "objects are removed with destroy.object(obj) or destroy.object(\"Name\")",
        "destroy.object(\"Coin\")",
    ),
    Doc::mistake(
        "mistake.GameObject.queueFree",
        "destroy.object(obj)",
        "objects are removed with destroy.object(obj) or destroy.object(\"Name\")",
        "destroy.object(\"Coin\")",
    ),
    Doc::mistake(
        "mistake.GameObject.hide",
        "obj.visible = false",
        "to hide an object write obj.visible = false",
        "Ghost.visible = false",
    )
    .notes(&["visible = false hides the object and its children; obj.alpha = 0 only makes it see-through"]),
    Doc::mistake(
        "mistake.GameObject.show",
        "obj.visible = true",
        "to show a hidden object write obj.visible = true",
        "Ghost.visible = true",
    )
    .notes(&["visible = false hides the object and its children; obj.alpha = 0 only makes it see-through"]),
    Doc::mistake(
        "mistake.GameObject.isVisible",
        "obj.visible = true / false",
        "an object is shown or hidden with obj.visible = true / false",
        "if Ghost.visible then Ghost.visible = false end",
    ),
    Doc::mistake(
        "mistake.GameObject.setVisible",
        "obj.visible = true / false",
        "an object is shown or hidden with obj.visible = true / false",
        "if Ghost.visible then Ghost.visible = false end",
    ),
    Doc::mistake(
        "mistake.GameObject.setVisibility",
        "obj.visible = true / false",
        "an object is shown or hidden with obj.visible = true / false",
        "if Ghost.visible then Ghost.visible = false end",
    ),
    Doc::mistake(
        "mistake.GameObject.is_visible",
        "obj.visible = true / false",
        "an object is shown or hidden with obj.visible = true / false",
        "if Ghost.visible then Ghost.visible = false end",
    ),
    Doc::mistake(
        "mistake.GameObject.flipY",
        "obj.flipX = true",
        "pictures can only be mirrored left to right: obj.flipX = true",
        "Player.flipX = true",
    ),
    Doc::mistake(
        "mistake.name.hide",
        "visible = false",
        "to hide an object write visible = false (obj.visible outside the class)",
        "visible = false",
    )
    .notes(&["visible = false hides the object and its children; obj.alpha = 0 only makes it see-through"]),
    Doc::mistake(
        "mistake.name.show",
        "visible = true",
        "to show a hidden object write visible = true (obj.visible outside the class)",
        "visible = true",
    )
    .notes(&["visible = false hides the object and its children; obj.alpha = 0 only makes it see-through"]),
    Doc::mistake(
        "mistake.name.isVisible",
        "visible = true / false",
        "an object is shown or hidden with visible = true / false (obj.visible outside the class)",
        "if visible then visible = false end",
    ),
    Doc::mistake(
        "mistake.name.setVisible",
        "visible = true / false",
        "an object is shown or hidden with visible = true / false (obj.visible outside the class)",
        "if visible then visible = false end",
    ),
    Doc::mistake(
        "mistake.name.setVisibility",
        "visible = true / false",
        "an object is shown or hidden with visible = true / false (obj.visible outside the class)",
        "if visible then visible = false end",
    ),
    Doc::mistake(
        "mistake.name.is_visible",
        "visible = true / false",
        "an object is shown or hidden with visible = true / false (obj.visible outside the class)",
        "if visible then visible = false end",
    ),
    Doc::mistake(
        "mistake.name.flipY",
        "flipX = true",
        "pictures can only be mirrored left to right: flipX = true (obj.flipX outside the class)",
        "flipX = true",
    ),
    Doc::mistake(
        "mistake.GameObject.Hide",
        "obj.visible = false",
        "to hide an object write obj.visible = false",
        "Ghost.visible = false",
    ),
    Doc::mistake(
        "mistake.name.Hide",
        "visible = false",
        "to hide an object write visible = false (obj.visible outside the class)",
        "visible = false",
    ),
    Doc::mistake(
        "mistake.GameObject.setHidden",
        "obj.visible = true / false",
        "an object is shown or hidden with obj.visible = true / false",
        "if Ghost.visible then Ghost.visible = false end",
    ),
    Doc::mistake(
        "mistake.name.setHidden",
        "visible = true / false",
        "an object is shown or hidden with visible = true / false (obj.visible outside the class)",
        "if visible then visible = false end",
    ),
    Doc::mistake(
        "mistake.GameObject.toggleVisible",
        "obj.visible = true / false",
        "an object is shown or hidden with obj.visible = true / false",
        "if Ghost.visible then Ghost.visible = false end",
    ),
    Doc::mistake(
        "mistake.name.toggleVisible",
        "visible = true / false",
        "an object is shown or hidden with visible = true / false (obj.visible outside the class)",
        "if visible then visible = false end",
    ),
    Doc::mistake(
        "mistake.GameObject.isFlipped",
        "obj.flipX = true / false",
        "a picture is mirrored left to right with obj.flipX = true / false",
        "Player.flipX = true",
    ),
    Doc::mistake(
        "mistake.name.isFlipped",
        "flipX = true / false",
        "a picture is mirrored left to right with flipX = true / false (obj.flipX outside the class)",
        "flipX = true",
    ),
    Doc::mistake(
        "mistake.GameObject.setFlipX",
        "obj.flipX = true / false",
        "a picture is mirrored left to right with obj.flipX = true / false",
        "Player.flipX = true",
    ),
    Doc::mistake(
        "mistake.name.setFlipX",
        "flipX = true / false",
        "a picture is mirrored left to right with flipX = true / false (obj.flipX outside the class)",
        "flipX = true",
    ),
    Doc::mistake(
        "mistake.GameObject.setPosition",
        "obj.xy = x, y",
        "set the position with obj.xy = x, y (or obj.x, obj.y)",
        "Player.xy = 0, 200",
    ),
    Doc::mistake(
        "mistake.GameObject.moveTo",
        "obj.xy = x, y",
        "set the position with obj.xy = x, y; obj.move(dx, dy) moves by a step",
        "Player.xy = 0, 200",
    ),
    Doc::mistake(
        "mistake.GameObject.rotate",
        "obj.rotation += degrees",
        "turn an object with its rotation: obj.rotation += degrees",
        "Wheel.rotation += 90",
    ),
    Doc::mistake(
        "mistake.GameObject.setColor",
        "obj.color = r, g, b",
        "set the color with obj.color = r, g, b (or RGB(...), \"#rrggbb\")",
        "Player.color = 255, 0, 0",
    ),
    // ---- sounds (M11) -------------------------------------------------------------
    Doc::mistake(
        "mistake.audio.playSound",
        "audio.play(name)",
        "use audio.play(name)",
        "audio.play(\"Jump\")",
    ),
    Doc::mistake(
        "mistake.audio.playSfx",
        "audio.play(name)",
        "use audio.play(name)",
        "audio.play(\"Jump\")",
    ),
    Doc::mistake(
        "mistake.audio.playMusic",
        "audio.play(name, true)",
        "use audio.play(name, true) to repeat music forever",
        "audio.play(\"Music\", true)",
    ),
    Doc::mistake(
        "mistake.audio.load",
        "load.audio(name, path)",
        "sounds are loaded with load.audio(name, path)",
        "load.audio(\"Jump\", \"jump.wav\")",
    ),
    Doc::mistake(
        "mistake.audio.loadSound",
        "load.audio(name, path)",
        "sounds are loaded with load.audio(name, path)",
        "load.audio(\"Jump\", \"jump.wav\")",
    ),
    Doc::mistake(
        "mistake.audio.stop",
        "sound.stop()",
        "stop a sound by its name: Music.stop; audio.volume = 0 silences all",
        "Music.stop",
    ),
    Doc::mistake(
        "mistake.audio.stopAll",
        "sound.stop()",
        "stop a sound by its name: Music.stop; audio.volume = 0 silences all",
        "Music.stop",
    ),
    Doc::mistake(
        "mistake.audio.pause",
        "sound.pause()",
        "pause a sound by its name: Music.pause, then Music.resume",
        "Music.pause",
    ),
    Doc::mistake(
        "mistake.audio.pauseAll",
        "sound.pause()",
        "pause a sound by its name: Music.pause, then Music.resume",
        "Music.pause",
    ),
    Doc::mistake(
        "mistake.audio.setVolume",
        "audio.volume = percent",
        "set audio.volume, 0 (silent) to 100 (full)",
        "audio.volume = 50",
    ),
    Doc::mistake(
        "mistake.audio.masterVolume",
        "audio.volume = percent",
        "set audio.volume, 0 (silent) to 100 (full)",
        "audio.volume = 50",
    ),
    Doc::mistake(
        "mistake.audio.setMasterVolume",
        "audio.volume = percent",
        "set audio.volume, 0 (silent) to 100 (full)",
        "audio.volume = 50",
    ),
    Doc::mistake(
        "mistake.audio.getVolume",
        "audio.volume = percent",
        "set audio.volume, 0 (silent) to 100 (full)",
        "audio.volume = 50",
    ),
    Doc::mistake(
        "mistake.audio.mute",
        "audio.volume = 0",
        "write audio.volume = 0, and 100 to hear it again",
        "audio.volume = 0",
    ),
    Doc::mistake(
        "mistake.load.sound",
        "load.audio(name, path)",
        "sounds and music are loaded with load.audio(name, path)",
        "load.audio(\"Jump\", \"jump.wav\")",
    ),
    Doc::mistake(
        "mistake.load.music",
        "load.audio(name, path)",
        "sounds and music are loaded with load.audio(name, path)",
        "load.audio(\"Jump\", \"jump.wav\")",
    ),
    Doc::mistake(
        "mistake.load.sfx",
        "load.audio(name, path)",
        "sounds and music are loaded with load.audio(name, path)",
        "load.audio(\"Jump\", \"jump.wav\")",
    ),
    Doc::mistake(
        "mistake.name.sound",
        "audio.play(name)",
        "sounds are in the audio module: load.audio(name, path), then audio.play(name)",
        "audio.play(\"Jump\")",
    ),
    Doc::mistake(
        "mistake.name.Sound",
        "audio.play(name)",
        "sounds are in the audio module: load.audio(name, path), then audio.play(name)",
        "audio.play(\"Jump\")",
    ),
    Doc::mistake(
        "mistake.name.music",
        "audio.play(name)",
        "sounds are in the audio module: load.audio(name, path), then audio.play(name)",
        "audio.play(\"Jump\")",
    ),
    Doc::mistake(
        "mistake.name.Music",
        "audio.play(name)",
        "sounds are in the audio module: load.audio(name, path), then audio.play(name)",
        "audio.play(\"Jump\")",
    ),
    Doc::mistake(
        "mistake.name.Audio",
        "audio.play(name)",
        "sounds are in the audio module: load.audio(name, path), then audio.play(name)",
        "audio.play(\"Jump\")",
    ),
    Doc::mistake(
        "mistake.name.sfx",
        "audio.play(name)",
        "sounds are in the audio module: load.audio(name, path), then audio.play(name)",
        "audio.play(\"Jump\")",
    ),
    Doc::mistake(
        "mistake.name.SoundManager",
        "audio.play(name)",
        "sounds are in the audio module: load.audio(name, path), then audio.play(name)",
        "audio.play(\"Jump\")",
    ),
    Doc::mistake(
        "mistake.name.AudioManager",
        "audio.play(name)",
        "sounds are in the audio module: load.audio(name, path), then audio.play(name)",
        "audio.play(\"Jump\")",
    ),
    Doc::mistake(
        "mistake.name.playSound",
        "audio.play(name)",
        "use audio.play(name) (load the sound first with load.audio)",
        "audio.play(\"Jump\")",
    ),
    Doc::mistake(
        "mistake.name.PlaySound",
        "audio.play(name)",
        "use audio.play(name) (load the sound first with load.audio)",
        "audio.play(\"Jump\")",
    ),
    Doc::mistake(
        "mistake.name.play_sound",
        "audio.play(name)",
        "use audio.play(name) (load the sound first with load.audio)",
        "audio.play(\"Jump\")",
    ),
    Doc::mistake(
        "mistake.name.playMusic",
        "audio.play(name)",
        "use audio.play(name) (load the sound first with load.audio)",
        "audio.play(\"Jump\")",
    ),
    Doc::mistake(
        "mistake.name.play",
        "audio.play(name)",
        "use audio.play(name) (load the sound first with load.audio)",
        "audio.play(\"Jump\")",
    ),
    Doc::mistake(
        "mistake.Sound.loop",
        "sound.play(true)",
        "repeat forever with Music.play(true) or audio.play(name, true)",
        "Music.play(true)",
    ),
    Doc::mistake(
        "mistake.Sound.looping",
        "sound.play(true)",
        "repeat forever with Music.play(true) or audio.play(name, true)",
        "Music.play(true)",
    ),
    Doc::mistake(
        "mistake.Sound.setLoop",
        "sound.play(true)",
        "repeat forever with Music.play(true) or audio.play(name, true)",
        "Music.play(true)",
    ),
    Doc::mistake(
        "mistake.Sound.loops",
        "sound.play(true)",
        "repeat forever with Music.play(true) or audio.play(name, true)",
        "Music.play(true)",
    ),
    Doc::mistake(
        "mistake.Sound.setVolume",
        "sound.volume = percent",
        "set Music.volume, 0 (silent) to 100 (full)",
        "Music.volume = 80",
    ),
    Doc::mistake(
        "mistake.Sound.getVolume",
        "sound.volume = percent",
        "set Music.volume, 0 (silent) to 100 (full)",
        "Music.volume = 80",
    ),
    Doc::mistake(
        "mistake.Sound.mute",
        "sound.volume = 0",
        "write Music.volume = 0, and 100 to hear it again",
        "Music.volume = 0",
    ),
    Doc::mistake(
        "mistake.Sound.unpause",
        "sound.resume()",
        "use Music.resume",
        "Music.resume",
    ),
    Doc::mistake(
        "mistake.Sound.fade",
        "sound.volume.smooth = percent, seconds",
        "fade with Music.volume.smooth = 0, 2",
        "Music.volume.smooth = 0, 2",
    ),
    Doc::mistake(
        "mistake.Sound.fadeOut",
        "sound.volume.smooth = percent, seconds",
        "fade with Music.volume.smooth = 0, 2",
        "Music.volume.smooth = 0, 2",
    ),
    // ---- M12: animations, saves, scenes ------------------------------------------------
    Doc::mistake(
        "mistake.create.animation",
        "create.Animation(name, picture, ...)",
        "Animation is written with a capital A: create.Animation(...)",
        "create.Animation(\"CatRun\", \"cat1.png\", \"cat2.png\")",
    ),
    Doc::mistake(
        "mistake.create.AnimatedSprite",
        "create.Animation(name, picture, ...)",
        "make the animation with create.Animation, then play it on any object",
        "create.Animation(\"CatRun\", \"cat1.png\", \"cat2.png\")",
    )
    .notes(&["Player.animation.play(\"CatRun\", 12, true)"]),
    Doc::mistake(
        "mistake.create.Sprite",
        "create.Square(name, x, y, width, height)",
        "every object can show a picture: make a square and set its texture",
        "create.Square(\"Cat\", 0, 0, 64, 64).texture = load.texture(\"cat.png\")",
    ),
    Doc::mistake(
        "mistake.load.animation",
        "create.Animation(name, picture, ...)",
        "animations are made with create.Animation(name, pictures...)",
        "create.Animation(\"CatRun\", \"cat1.png\", \"cat2.png\")",
    ),
    Doc::mistake(
        "mistake.load.Animation",
        "create.Animation(name, picture, ...)",
        "animations are made with create.Animation(name, pictures...)",
        "create.Animation(\"CatRun\", \"cat1.png\", \"cat2.png\")",
    ),
    Doc::mistake(
        "mistake.GameObject.play",
        "obj.animation.play(name, fps = 12, loop = true)",
        "animations play through obj.animation: Player.animation.play(\"CatRun\")",
        "Player.animation.play(\"CatRun\", 12, true)",
    )
    .notes(&["sounds play with audio.play(\"Jump\")"]),
    Doc::mistake(
        "mistake.GameObject.playAnimation",
        "obj.animation.play(name, fps = 12, loop = true)",
        "animations play through obj.animation: Player.animation.play(\"CatRun\")",
        "Player.animation.play(\"CatRun\", 12, true)",
    ),
    Doc::mistake(
        "mistake.GameObject.stopAnimation",
        "obj.animation.stop",
        "animations stop through obj.animation: Player.animation.stop",
        "Player.animation.stop",
    )
    .notes(&["Player.animation.pause freezes on the current frame"]),
    Doc::mistake(
        "mistake.GameObject.pauseAnimation",
        "obj.animation.pause",
        "animations pause through obj.animation: Player.animation.pause",
        "Player.animation.pause",
    ),
    Doc::mistake(
        "mistake.GameObject.resumeAnimation",
        "obj.animation.resume",
        "a paused animation goes on with obj.animation.resume",
        "Player.animation.resume",
    ),
    Doc::mistake(
        "mistake.GameObject.animate",
        "obj.animation.play(name, fps = 12, loop = true)",
        "animations play through obj.animation: Player.animation.play(\"CatRun\")",
        "Player.animation.play(\"CatRun\", 12, true)",
    ),
    Doc::mistake(
        "mistake.GameObject.anim",
        "obj.animation.play(name, fps = 12, loop = true)",
        "the part is called animation: Player.animation.play(\"CatRun\")",
        "Player.animation.play(\"CatRun\", 12, true)",
    ),
    Doc::mistake(
        "mistake.GameObject.animator",
        "obj.animation.play(name, fps = 12, loop = true)",
        "the part is called animation: Player.animation.play(\"CatRun\")",
        "Player.animation.play(\"CatRun\", 12, true)",
    ),
    Doc::mistake(
        "mistake.Animation.start",
        "obj.animation.play(name, fps = 12, loop = true)",
        "an animation starts with play: Player.animation.play(\"CatRun\")",
        "Player.animation.play(\"CatRun\", 12, true)",
    ),
    Doc::mistake(
        "mistake.Animation.set",
        "obj.animation.play(name, fps = 12, loop = true)",
        "an animation starts with play: Player.animation.play(\"CatRun\")",
        "Player.animation.play(\"CatRun\", 12, true)",
    ),
    Doc::mistake(
        "mistake.Animation.frame",
        "obj.animation.play(name, fps = 12, loop = true)",
        "frames change by themselves; for one still picture set obj.texture",
        "Player.texture = load.texture(\"cat_idle.png\")",
    ),
    Doc::mistake(
        "mistake.Animation.fps",
        "obj.animation.speed = framesPerSecond",
        "the frame rate is animation.speed",
        "Player.animation.speed = 12",
    ),
    Doc::mistake(
        "mistake.Animation.looping",
        "obj.animation.loop = true / false",
        "it is animation.loop",
        "Player.animation.loop = false",
    ),
    Doc::mistake(
        "mistake.save.load",
        "load.data(key, default = nil)",
        "saved values are read with load.data(key)",
        "var best = load.data(\"Record\", 0)",
    ),
    Doc::mistake(
        "mistake.save.get",
        "load.data(key, default = nil)",
        "saved values are read with load.data(key)",
        "var best = load.data(\"Record\", 0)",
    ),
    Doc::mistake(
        "mistake.save.read",
        "load.data(key, default = nil)",
        "saved values are read with load.data(key)",
        "var best = load.data(\"Record\", 0)",
    ),
    Doc::mistake(
        "mistake.save.game",
        "save.all()",
        "save.all() saves every global variable; save.data(key, value) saves one value",
        "save.data(\"Record\", score)",
    ),
    Doc::mistake(
        "mistake.load.save",
        "load.data(key, default = nil)",
        "saved values are read with load.data(key)",
        "var best = load.data(\"Record\", 0)",
    ),
    Doc::mistake(
        "mistake.load.value",
        "load.data(key, default = nil)",
        "saved values are read with load.data(key)",
        "var best = load.data(\"Record\", 0)",
    ),
    Doc::mistake(
        "mistake.load.all",
        "load.data(key, default = nil)",
        "read each saved value with load.data(key); globals saved by save.all() too",
        "var best = load.data(\"Record\", 0)",
    ),
    Doc::mistake(
        "mistake.name.Save",
        "save.data(key, value)",
        "the module is lowercase: save.data(key, value), load.data(key)",
        "save.data(\"Record\", score)",
    ),
    Doc::mistake(
        "mistake.name.Scene",
        "scene.switch(name)",
        "the module is lowercase: scene.switch(\"Level2\")",
        "scene.switch(\"Level2\")",
    ),
    Doc::mistake(
        "mistake.scene.next",
        "scene.switch(name)",
        "scenes have names: scene.switch(\"Level2\")",
        "scene.switch(\"Level2\")",
    ),
    Doc::mistake(
        "mistake.scene.restart",
        "scene.reload()",
        "scene.reload starts this scene again; game.restart starts the whole game again",
        "scene.reload()",
    ),
    Doc::mistake(
        "mistake.game.reload",
        "game.restart()",
        "the whole game starts again with game.restart; one scene with scene.reload",
        "game.restart",
    ),
    // ---- groups (docs/m16.md §6) -------------------------------------------------------
    Doc::function(
        "create.Group",
        "create.Group(name, objects...)",
        "a group of objects: change them all with one line",
        "create.Group(\"Menu\", PlayButton, Score)",
    ).notes(&[
        "objects by name (in quotes or bare) or the objects themselves; a name also takes objects made later",
        "Menu.visible = false, Menu.alpha.smooth = 0, 0.5 and Menu.x += 300 change every object of the group",
        "pressed(\"Menu\") runs when any object of the group is pressed",
        "when an object has the same name, write group.Menu for the group",
    ]),
    Doc::function(
        "create.group",
        "create.Group(name, objects...)",
        "a group of objects (create.group works too)",
        "create.group(\"Coins\", \"Coin\")",
    ),
    Doc::function(
        "find.group",
        "find.group(name)",
        "the group with this name, or nil",
        "var menu = find.group(\"Menu\")",
    ),
    Doc::function(
        "destroy.group",
        "destroy.group(name)",
        "every object of the group, and the group",
        "destroy.group(\"Menu\")",
    ).notes(&[
        "to keep the objects and only end the group: Menu.objects = nil",
    ]),
    Doc::module(
        "group",
        "groups by name; write group.Menu when an object is also named Menu",
        "group.Menu.visible = false",
        &["create.Group", "find.group", "destroy.group"],
    ),
    Doc::property(
        "Group.visible",
        "group.visible = true / false",
        "shows or hides every object of the group",
        "Menu.visible = false",
    ).notes(&[
        "reading gives the first object's value",
    ]),
    Doc::property(
        "Group.alpha",
        "group.alpha = percent",
        "the alpha of every object of the group (0 to 100)",
        "Menu.alpha.smooth = 0, 0.5",
    ),
    Doc::property(
        "Group.color",
        "group.color = color",
        "the color of every object of the group",
        "Menu.color = RGB(255, 0, 0)",
    ),
    Doc::property(
        "Group.x",
        "group.x = x",
        "moves the whole group: the first object gets x, the others keep their distance",
        "Menu.x += 300",
    ),
    Doc::property(
        "Group.y",
        "group.y = y",
        "moves the whole group up or down: the first object gets y",
        "Menu.y -= 100",
    ),
    Doc::property(
        "Group.xy",
        "group.xy = x, y",
        "moves the whole group: the first object gets x, y",
        "Menu.xy = 0, 0",
    ),
    Doc::property(
        "Group.objects",
        "group.objects = \"Name\", obj, ...",
        "the objects of the group (a list to read); setting it replaces them",
        "for o in Menu.objects do o.rotation = 45 end",
    ).notes(&[
        "Menu.objects = nil empties the group; the objects stay",
        "for what a group does not set (rotation, texture, jump), use a loop over objects",
    ]),
    Doc::property(
        "Group.count",
        "group.count",
        "how many objects the group has now (read only)",
        "print(Menu.count)",
    ),
    Doc::property(
        "Group.name",
        "group.name",
        "the name of the group (read only)",
        "print(Menu.name)",
    ),
    Doc::property(
        "Group.exists",
        "group.exists",
        "true while the group exists (destroy.group and a new scene end it)",
        "if Menu.exists then Menu.visible = true end",
    ),
    Doc::method(
        "Group.add",
        "group.add(objects...)",
        "adds objects or names to the group",
        "Menu.add(Coin)",
    ),
    Doc::method(
        "Group.remove",
        "group.remove(objects...)",
        "takes objects or names out of the group (the objects stay in the scene)",
        "Menu.remove(Score)",
    ),
];
