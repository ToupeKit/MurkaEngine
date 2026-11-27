//! Documentation of the engine API for error hints and (later) the editor's autocomplete
//! (`docs/murkapl.md` §22.1, `docs/engine-api.md`). One entry per engine module, module
//! member, engine class member, handler event and special argument kind. A test checks that
//! every registered engine native and property has an entry.

use murka_lang::Doc;

/// `usage:` and `example:` of property `name` of engine class `class` (`GameObject`
/// members also apply to `Text` and script classes), for a wrong value.
pub(crate) fn property_hints(class: &str, name: &str) -> Vec<String> {
    let find = |c: &str| {
        let key = format!("{c}.{name}");
        DOCS.iter().find(|d| d.name == key)
    };
    let Some(doc) = find(class).or_else(|| find("GameObject")) else {
        return Vec::new();
    };
    let mut hints = vec![
        format!("usage: {}", doc.usage),
        format!("example: {}", doc.example),
    ];
    if class == "Text" && name == "size" {
        // `T.size = 20` meant bigger letters.
        hints.push(format!("note: {TEXT_SIZE_NOTE}"));
    }
    hints
}

/// `usage:` and `example:` of the entry `key` (`game.paused`, `camera.zoom`).
pub(crate) fn doc_hints(key: &str) -> Vec<String> {
    match DOCS.iter().find(|d| d.name == key) {
        Some(doc) => vec![
            format!("usage: {}", doc.usage),
            format!("example: {}", doc.example),
        ],
        None => Vec::new(),
    }
}

/// The hints for a value that is not a color (`A.color = "red"`): the forms a color can
/// have.
pub(crate) fn color_hints(class: &str) -> Vec<String> {
    let mut hints = property_hints(class, "color");
    hints.push(
        "note: a color is 3 or 4 numbers, \"#rrggbb\", RGB(r, g, b) or RGBA(r, g, b, alpha); \
         colors have no names"
            .to_owned(),
    );
    hints
}

/// Under a wrong letter size of a text (`T.fontSize = 20`, `T.size = 20`).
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
    ),
    Doc::constant(
        "static",
        "obj.type = static",
        "a physics body that never moves",
        "Ground.type = static",
    ),
    Doc::constant(
        "kinematic",
        "obj.type = kinematic",
        "a physics body moved only by code",
        "Lift.type = kinematic",
    ),
    // ---- create ------------------------------------------------------------------------
    Doc::module(
        "create",
        "makes objects",
        "create.Square(\"Wall\", 0, -300, 600, 40)",
        &["create.Square", "create.Circle", "create.Text"],
    ),
    Doc::function(
        "create.Square",
        "create.Square(name, x, y, width, height)",
        "a rectangle object",
        "create.Square(\"Wall\", 0, -300, 600, 40)",
    )
    .aliases(&["Rect", "Rectangle", "Box", "square"]),
    Doc::function(
        "create.Circle",
        "create.Circle(name, x, y, radius)",
        "a circle object",
        "create.Circle(\"Ball\", 0, 0, 25)",
    )
    .aliases(&["circle", "Ball"]),
    Doc::function(
        "create.Text",
        "create.Text(name, x, y, scale, color, text)",
        "a text object",
        "create.Text(\"Score\", 0, 300, 1, RGB(255, 255, 255), \"Score: 0\")",
    )
    .aliases(&["text", "Label"]),
    Doc::function(
        "create.Animation",
        "create.Animation(name, picture, ...)",
        "a frame animation (M12)",
        "create.Animation(\"CatRun\", \"cat1.png\", \"cat2.png\")",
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
        &["find.object", "find.class"],
    ),
    Doc::function(
        "find.object",
        "find.object(name)",
        "the object with this name, or nil",
        "var score = find.object(\"Score\")",
    )
    .aliases(&["obj", "get"]),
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
        &["load.texture", "load.font", "load.data"],
    ),
    Doc::function(
        "load.texture",
        "load.texture(path)",
        "a picture (PNG or JPEG)",
        "Player.texture = load.texture(\"cat.png\")",
    )
    .aliases(&["image", "picture", "sprite", "png"]),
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
        "a sound or music (M11)",
        "load.audio(\"Jump\", \"jump.wav\")",
    )
    .aliases(&["sound", "music"]),
    Doc::function(
        "load.data",
        "load.data(key, default = nil)",
        "a saved value, or the default",
        "var best = load.data(\"Record\", 0)",
    )
    .aliases(&["load", "get"]),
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
    .aliases(&["save", "set", "store"]),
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
    .aliases(&["go", "change", "open", "goto"]),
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
    ),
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
        "stops physics, update, smooth changes and wait",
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
    ),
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
    ),
    Doc::property(
        "screen.height",
        "screen.height",
        "height of the visible area in game pixels",
        "var top = screen.height / 2",
    ),
    Doc::property(
        "screen.orientation",
        "screen.orientation",
        "\"portrait\" or \"landscape\"",
        "if screen.orientation == \"portrait\" then print(\"tall\") end",
    ),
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
        "what part of the world is shown",
        "camera.follow(\"Player\")",
        &["camera.follow", "camera.zoom", "camera.reset"],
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
        "sounds and music by name (M11)",
        "load.audio(\"Jump\", \"jump.wav\")",
        &["load.audio"],
    ),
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
    .aliases(&["opacity", "transparency", "visible", "visibility"]),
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
        "GameObject.type",
        "obj.type = dynamic / static / kinematic / nil",
        "the physics body type",
        "Player.type = dynamic",
    )
    .aliases(&["body", "physics"]),
    Doc::property(
        "GameObject.gravity",
        "obj.gravity = percent",
        "percent of the game's gravity; 100 = normal",
        "Balloon.gravity = -20",
    ),
    Doc::property(
        "GameObject.body",
        "obj.body.rounding / .shape / .canRotate",
        "physics body settings",
        "Player.body.canRotate = false",
    ),
    Doc::property(
        "GameObject.groundCheck",
        "obj.groundCheck.distance / .angle",
        "how isGrounded looks for ground",
        "Player.groundCheck.angle = 45",
    ),
    Doc::property(
        "GameObject.animation",
        "obj.animation.play(name)",
        "frame animations (M12)",
        "Player.animation.play(\"Run\")",
    ),
    Doc::property(
        "GameObject.isGrounded",
        "obj.isGrounded",
        "true when standing on something (M10)",
        "if isGrounded then jump(500) end",
    )
    .aliases(&["grounded", "onGround", "isOnGround"]),
    Doc::method(
        "GameObject.move",
        "obj.move(dx, dy)",
        "moves by dx, dy (stops at walls with physics)",
        "Player.move(-5, 0)",
    )
    .aliases(&["moveBy", "walk", "go"]),
    Doc::method(
        "GameObject.jump",
        "obj.jump(force)",
        "jumps up (M10)",
        "Player.jump(500)",
    )
    .aliases(&["hop"]),
    Doc::method(
        "GameObject.isTouching",
        "obj.isTouching(name)",
        "true while touching that object (M10)",
        "if Player.isTouching(\"Spikes\") then scene.reload end",
    )
    .aliases(&["touching", "collides", "isColliding"]),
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
    ),
    Doc::property(
        "Body.shape",
        "obj.body.shape = \"auto\" / nil",
        "the collision shape",
        "Ghost.body.shape = nil",
    ),
    Doc::property(
        "Body.canRotate",
        "obj.body.canRotate = true / false",
        "false keeps a dynamic object upright",
        "Player.body.canRotate = false",
    ),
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
    .notes(&["by class: func collision.class(\"Player\", \"Enemy\") ... end"]),
    Doc::handler(
        "handler.back",
        "func back() ... end",
        "the Android Back button (no name in quotes)",
        "func back() game.exit end",
    ),
    // ---- common mistakes (`murka_lang::DocKind::Mistake`) ------------------------------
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
        "obj.alpha = 0",
        "to hide an object make it invisible: obj.alpha = 0",
        "Ghost.alpha = 0",
    )
    .notes(&["alpha goes from 0 (invisible) to 100 (solid)"]),
    Doc::mistake(
        "mistake.GameObject.show",
        "obj.alpha = 100",
        "to show a hidden object make it solid: obj.alpha = 100",
        "Ghost.alpha = 100",
    )
    .notes(&["alpha goes from 0 (invisible) to 100 (solid)"]),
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
];
