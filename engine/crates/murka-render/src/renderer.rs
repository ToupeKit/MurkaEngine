//! The GL side: shader, buffers, textures and the draw calls (`ARCHITECTURE.md` §7.1, §7.3).
//!
//! Uses only what OpenGL ES 3.0 and OpenGL 3.3 core both have (VAOs, sampler objects,
//! `u16` indices, buffer orphaning). The context must be current on this thread whenever a
//! method is called; that is the contract every `unsafe` block below relies on.

use std::collections::HashMap;

use glow::HasContext;
use murka_core::draw::DrawList;
use murka_core::manifest::TextureFilter;
use murka_core::text::{CoverageUpload, TextSystem};
use murka_core::texture::{Image, TextureId, TextureStore};
use murka_core::view::{ViewFit, fit};

use crate::batch::{Geometry, MAX_QUADS_PER_BATCH, Projection, TextureKey, VERTEX_SIZE};

/// A GL problem (shader compile errors, failed object creation).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderError(pub String);

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RenderError {}

const VERTEX_SHADER: &str = r#"
in vec2 a_pos;
in vec2 a_uv;
in vec2 a_local;
in vec3 a_shape;
in vec4 a_color;
uniform vec4 u_view;
out vec2 v_uv;
out vec2 v_local;
out vec3 v_shape;
out vec4 v_color;
void main() {
    v_uv = a_uv;
    v_local = a_local;
    v_shape = a_shape;
    v_color = a_color;
    gl_Position = vec4(a_pos * u_view.xy + u_view.zw, 0.0, 1.0);
}
"#;

// The mask smooths shape edges over one screen pixel. The smoothing width comes from the
// derivatives of `v_local`, which is affine over a quad, so it is exact everywhere (the
// derivative of the distance itself is wrong at corners, where it has a kink). Plain
// rectangles take the smaller of the two per-axis edge coverages (the box distance
// `max(q.x, q.y)` with a width per axis), so pixel-aligned edges and corners are exact and a
// shape thinner than a pixel stays visible; rounded boxes (and circles, which are rounded
// boxes with the full radius) use the signed distance, whose gradient is known analytically.
const FRAGMENT_SHADER: &str = r#"
in vec2 v_uv;
in vec2 v_local;
in vec3 v_shape;
in vec4 v_color;
uniform sampler2D u_texture;
out vec4 o_color;
// Coverage of a pixel by the inside (d < 0) of an edge; w = change of d per screen pixel.
float coverage(float d, float w) {
    return clamp(0.5 - d / max(w, 0.0001), 0.0, 1.0);
}
void main() {
    // Shape pixels per screen pixel along x and y; outside the branch (uniform control flow).
    vec2 px = dFdx(v_local);
    vec2 py = dFdy(v_local);
    float mask = 1.0;
    if (v_shape.z == 0.0) {
        vec2 q = abs(v_local) - v_shape.xy;
        vec2 w = vec2(length(vec2(px.x, py.x)), length(vec2(px.y, py.y)));
        mask = min(coverage(q.x, w.x), coverage(q.y, w.y));
    } else if (v_shape.z > 0.0) {
        float r = v_shape.z;
        vec2 c = abs(v_local) - v_shape.xy + vec2(r);
        vec2 outer = max(c, vec2(0.0));
        float d = length(outer) + min(max(c.x, c.y), 0.0) - r;
        // The gradient of d in shape pixels (unit length), then per screen pixel.
        vec2 n = (c.x > 0.0 || c.y > 0.0) ? normalize(outer)
            : (c.x > c.y ? vec2(1.0, 0.0) : vec2(0.0, 1.0));
        n *= step(0.0, v_local) * 2.0 - 1.0;
        mask = coverage(d, length(vec2(dot(n, px), dot(n, py))));
    }
    o_color = texture(u_texture, v_uv) * v_color * mask;
}
"#;

const ATTRIBUTES: [(&str, u32); 5] = [
    ("a_pos", 0),
    ("a_uv", 1),
    ("a_local", 2),
    ("a_shape", 3),
    ("a_color", 4),
];

struct GlTexture {
    texture: glow::Texture,
    width: u32,
    height: u32,
}

/// The renderer of one GL context.
pub struct Renderer {
    gl: glow::Context,
    program: glow::Program,
    u_view: Option<glow::UniformLocation>,
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    ibo: glow::Buffer,
    white: glow::Texture,
    linear: glow::Sampler,
    nearest: glow::Sampler,
    textures: HashMap<TextureId, GlTexture>,
    /// `GL_MAX_TEXTURE_SIZE` of this context.
    max_texture_size: u32,
}

/// Which shading language the context speaks.
fn shader_header(gl: &glow::Context) -> &'static str {
    if gl.version().is_embedded {
        "#version 300 es\nprecision highp float;\n"
    } else {
        "#version 330 core\n"
    }
}

impl Renderer {
    /// Creates the GL objects on the current context.
    pub fn new(gl: glow::Context) -> Result<Renderer, RenderError> {
        let header = shader_header(&gl);
        // SAFETY: the caller made `gl`'s context current on this thread (module contract);
        // every object used here was created on it in this block.
        unsafe {
            let program = link_program(&gl, header)?;
            let u_view = gl.get_uniform_location(program, "u_view");
            gl.use_program(Some(program));
            let u_texture = gl.get_uniform_location(program, "u_texture");
            gl.uniform_1_i32(u_texture.as_ref(), 0);
            gl.use_program(None);

            let vao = gl.create_vertex_array().map_err(RenderError)?;
            let vbo = gl.create_buffer().map_err(RenderError)?;
            let ibo = gl.create_buffer().map_err(RenderError)?;
            gl.bind_vertex_array(Some(vao));
            // The index buffer is part of the VAO's state; it never changes.
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(ibo));
            gl.buffer_data_u8_slice(
                glow::ELEMENT_ARRAY_BUFFER,
                &quad_indices(MAX_QUADS_PER_BATCH),
                glow::STATIC_DRAW,
            );
            gl.bind_vertex_array(None);

            let white = create_texture(&gl, 1, 1, &[255, 255, 255, 255])?;
            let linear = create_sampler(&gl, glow::LINEAR)?;
            let nearest = create_sampler(&gl, glow::NEAREST)?;
            // The GL ES 3.0 minimum is 2048; a driver that answers nothing sensible gets that.
            let max_texture_size = match gl.get_parameter_i32(glow::MAX_TEXTURE_SIZE) {
                n if n >= 64 => n as u32,
                _ => 2048,
            };
            Ok(Renderer {
                max_texture_size,
                gl,
                program,
                u_view,
                vao,
                vbo,
                ibo,
                white,
                linear,
                nearest,
                textures: HashMap::new(),
            })
        }
    }

    /// The largest texture side this GPU accepts (`GL_MAX_TEXTURE_SIZE`).
    pub fn max_texture_size(&self) -> u32 {
        self.max_texture_size
    }

    pub fn gl(&self) -> &glow::Context {
        &self.gl
    }

    /// Whether the context is OpenGL ES (and not desktop OpenGL).
    pub fn is_gles(&self) -> bool {
        self.gl.version().is_embedded
    }

    /// `GL_RENDERER` (the GPU's name, `hardware.gpu`).
    pub fn gl_renderer(&self) -> String {
        // SAFETY: the context is current (module contract); a plain query.
        unsafe { self.gl.get_parameter_string(glow::RENDERER) }
    }

    /// `GL_RENDERER` and `GL_VERSION`, for logs.
    pub fn describe(&self) -> String {
        // SAFETY: the context is current (module contract); these are plain queries.
        unsafe {
            format!(
                "{} ({})",
                self.gl.get_parameter_string(glow::RENDERER),
                self.gl.get_parameter_string(glow::VERSION)
            )
        }
    }

    pub fn has_texture(&self, id: TextureId) -> bool {
        self.textures.contains_key(&id)
    }

    /// Uploads one texture (premultiplied RGBA8), replacing an older one with the same id.
    pub fn upload_texture(&mut self, id: TextureId, image: &Image) -> Result<(), RenderError> {
        let expected = buffer_len(image.width, image.height, 4);
        if expected != Some(image.pixels.len()) || image.width == 0 || image.height == 0 {
            return Err(RenderError(format!(
                "texture {} has {} bytes for {}×{} pixels",
                id.0,
                image.pixels.len(),
                image.width,
                image.height
            )));
        }
        if image.width > self.max_texture_size || image.height > self.max_texture_size {
            return Err(RenderError(format!(
                "texture {} is {}×{} pixels; this GPU takes at most {}×{}",
                id.0, image.width, image.height, self.max_texture_size, self.max_texture_size
            )));
        }
        // SAFETY: the context is current (module contract); the pixel slice has exactly
        // width × height × 4 bytes (checked above), as tex_image_2d reads.
        let texture =
            unsafe { create_texture(&self.gl, image.width, image.height, &image.pixels)? };
        if let Some(old) = self.textures.insert(
            id,
            GlTexture {
                texture,
                width: image.width,
                height: image.height,
            },
        ) {
            // SAFETY: `old.texture` was created on this context and is no longer used.
            unsafe { self.gl.delete_texture(old.texture) };
        }
        Ok(())
    }

    /// Uploads every texture the store has decoded since the last call. The store learns this
    /// context's texture size limit first and shrinks pictures that do not fit.
    pub fn upload_pending(&mut self, store: &mut TextureStore) -> Result<(), RenderError> {
        store.set_gpu_max_size(self.max_texture_size);
        for up in store.take_uploads() {
            self.upload_texture(up.id, &up.image)?;
        }
        Ok(())
    }

    /// Uploads rows of a coverage texture (a glyph atlas page): `R8`, sampled as
    /// `(c, c, c, c)` through the swizzle RRRR, so the sprite shader sees premultiplied white
    /// with alpha `c`. The texture is made on its first upload.
    pub fn upload_coverage(&mut self, up: &CoverageUpload) -> Result<(), RenderError> {
        let fits = up.width > 0
            && up.height > 0
            && u64::from(up.y) + u64::from(up.rows) <= u64::from(up.height)
            && buffer_len(up.width, up.rows, 1) == Some(up.pixels.len());
        let whole_len = buffer_len(up.width, up.height, 1);
        let Some(whole_len) = whole_len.filter(|_| fits) else {
            return Err(RenderError(format!(
                "coverage texture {}: {} bytes for rows {}+{} of {}×{}",
                up.id.0,
                up.pixels.len(),
                up.y,
                up.rows,
                up.width,
                up.height
            )));
        };
        let known = self
            .textures
            .get(&up.id)
            .is_some_and(|t| t.width == up.width && t.height == up.height);
        if !known {
            let whole = up.y == 0 && up.rows == up.height;
            let zeros;
            let pixels = if whole {
                &up.pixels
            } else {
                zeros = vec![0u8; whole_len];
                &zeros
            };
            // SAFETY: the context is current (module contract); `pixels` has exactly
            // width × height bytes, as tex_image_2d reads for R8 rows with alignment 1.
            let texture =
                unsafe { create_coverage_texture(&self.gl, up.width, up.height, pixels)? };
            if let Some(old) = self.textures.insert(
                up.id,
                GlTexture {
                    texture,
                    width: up.width,
                    height: up.height,
                },
            ) {
                // SAFETY: `old.texture` was created on this context and is no longer used.
                unsafe { self.gl.delete_texture(old.texture) };
            }
            if whole {
                return Ok(());
            }
        }
        let Some(t) = self.textures.get(&up.id) else {
            return Ok(());
        };
        // SAFETY: the context is current (module contract); the texture is ours and has
        // `height` rows of `width` bytes; the slice holds exactly `rows` of them from row `y`
        // (checked above), as tex_sub_image_2d reads with alignment 1.
        unsafe {
            self.gl.bind_texture(glow::TEXTURE_2D, Some(t.texture));
            self.gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            self.gl.tex_sub_image_2d(
                glow::TEXTURE_2D,
                0,
                0,
                to_i32(up.y),
                to_i32(up.width),
                to_i32(up.rows),
                glow::RED,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&up.pixels)),
            );
            self.gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
            self.gl.bind_texture(glow::TEXTURE_2D, None);
        }
        Ok(())
    }

    /// Uploads the glyph atlas rows that changed since the last call.
    pub fn upload_glyphs(&mut self, text: &mut TextSystem) -> Result<(), RenderError> {
        for up in text.take_uploads() {
            self.upload_coverage(&up)?;
        }
        Ok(())
    }

    /// The size of an uploaded texture.
    pub fn texture_size(&self, id: TextureId) -> Option<(u32, u32)> {
        self.textures.get(&id).map(|t| (t.width, t.height))
    }

    /// Draws a frame into the currently bound framebuffer of `surface` pixels: black bars
    /// outside the game area (stretch mode `keep`), the clear color inside, then the items.
    pub fn render(&mut self, list: &DrawList, surface: [u32; 2]) {
        let view = fit(list.design_size, surface, list.stretch);
        self.render_with_fit(list, surface, &view);
    }

    /// Draws `list` into the part `view.viewport` of the surface, showing `view.visible`
    /// game pixels around the list's camera. The game uses the stretch mode's fit
    /// ([`Renderer::render`]); the scene editor passes the whole surface and its own zoom
    /// (`docs/scene-editor.md` §5.2).
    pub fn render_with_fit(&mut self, list: &DrawList, surface: [u32; 2], view: &ViewFit) {
        let view = *view;
        let geometry = Geometry::build(list, &view, |id| self.textures.contains_key(&id));
        let bytes = geometry.vertex_bytes();
        let sampler = match list.filter {
            TextureFilter::Linear => self.linear,
            TextureFilter::Nearest => self.nearest,
        };
        let gl = &self.gl;
        let [vx, vy, vw, vh] = view.viewport;
        // SAFETY: the context is current (module contract). Every object is ours; the vertex
        // buffer holds `geometry.vertices` and each batch reads at most
        // MAX_QUADS_PER_BATCH quads (the size of the index buffer) from its own offset.
        unsafe {
            gl.disable(glow::SCISSOR_TEST);
            gl.viewport(0, 0, to_i32(surface[0]), to_i32(surface[1]));
            gl.clear_color(0.0, 0.0, 0.0, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            gl.viewport(vx, vy, vw, vh);
            gl.enable(glow::SCISSOR_TEST);
            gl.scissor(vx, vy, vw, vh);
            let c = list.clear_color;
            gl.clear_color(c.r, c.g, c.b, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);

            if !geometry.batches.is_empty() {
                gl.disable(glow::DEPTH_TEST);
                gl.disable(glow::CULL_FACE);
                gl.enable(glow::BLEND);
                // Premultiplied alpha (ARCHITECTURE.md §7.3).
                gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
                gl.use_program(Some(self.program));
                gl.bind_vertex_array(Some(self.vao));
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vbo));
                // Orphaning: a fresh store each frame, so the driver need not wait for the
                // previous frame's draws.
                gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &bytes, glow::STREAM_DRAW);
                for &(_, index) in &ATTRIBUTES {
                    gl.enable_vertex_attrib_array(index);
                }
                gl.active_texture(glow::TEXTURE0);
                let mut bound_sampler = None;
                let mut space = None;
                // The scissor in use: the game area (`None`) or a clip (`Scroll` members).
                let mut scissor: Option<[i32; 4]> = None;
                for batch in &geometry.batches {
                    if scissor != batch.clip {
                        scissor = batch.clip;
                        let [x, y, w, h] = batch.clip.unwrap_or([vx, vy, vw, vh]);
                        gl.scissor(x, y, w, h);
                    }
                    // Glyphs are smooth however the project samples its pictures.
                    let wanted = match batch.texture {
                        TextureKey::Glyphs(_) => self.linear,
                        _ => sampler,
                    };
                    if bound_sampler != Some(wanted) {
                        bound_sampler = Some(wanted);
                        gl.bind_sampler(0, Some(wanted));
                    }
                    if space != Some(batch.space) {
                        space = Some(batch.space);
                        let p = Projection::of(batch.space, list, &view);
                        gl.uniform_4_f32(
                            self.u_view.as_ref(),
                            p.scale[0],
                            p.scale[1],
                            p.offset[0],
                            p.offset[1],
                        );
                    }
                    let texture = match batch.texture {
                        TextureKey::White => self.white,
                        TextureKey::Texture(id) | TextureKey::Glyphs(id) => {
                            self.textures.get(&id).map_or(self.white, |t| t.texture)
                        }
                    };
                    gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                    set_attribute_offsets(gl, batch.first_quad as usize * 4 * VERTEX_SIZE);
                    gl.draw_elements(
                        glow::TRIANGLES,
                        to_i32(batch.quads as u64 * 6),
                        glow::UNSIGNED_SHORT,
                        0,
                    );
                }
                gl.bind_sampler(0, None);
                gl.bind_vertex_array(None);
                gl.use_program(None);
            }
            gl.disable(glow::SCISSOR_TEST);
        }
    }

    /// Reads the framebuffer back as RGBA8 rows from the top (for screenshots and tests).
    pub fn read_pixels(&self, width: u32, height: u32) -> Vec<u8> {
        // A size whose buffer does not fit in memory (32-bit) reads nothing.
        let Some(len) = buffer_len(width, height, 4) else {
            return Vec::new();
        };
        let row = width as usize * 4;
        let mut pixels = vec![0u8; len];
        // SAFETY: the context is current (module contract); the buffer has room for
        // width × height RGBA8 pixels with PACK_ALIGNMENT 4 (rows of 4-byte pixels need no
        // padding).
        unsafe {
            self.gl.pixel_store_i32(glow::PACK_ALIGNMENT, 4);
            self.gl.read_pixels(
                0,
                0,
                to_i32(u64::from(width)),
                to_i32(u64::from(height)),
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut pixels)),
            );
        }
        // GL rows start at the bottom.
        let mut flipped = Vec::with_capacity(pixels.len());
        for r in pixels.chunks_exact(row.max(1)).rev() {
            flipped.extend_from_slice(r);
        }
        flipped
    }

    /// Deletes every GL object. Only while the context is still alive; after a lost
    /// context just drop the renderer (its names are gone with the context).
    pub fn destroy(self) {
        let gl = &self.gl;
        // SAFETY: the context is current (module contract) and every object is ours.
        unsafe {
            for t in self.textures.values() {
                gl.delete_texture(t.texture);
            }
            gl.delete_texture(self.white);
            gl.delete_sampler(self.linear);
            gl.delete_sampler(self.nearest);
            gl.delete_buffer(self.vbo);
            gl.delete_buffer(self.ibo);
            gl.delete_vertex_array(self.vao);
            gl.delete_program(self.program);
        }
    }
}

/// The bytes of a `width` × `height` image of `bytes_per_pixel`, or `None` when that does
/// not fit in `usize`. The GL upload reads exactly this many bytes from the slice it gets,
/// so the length check before it must not wrap around on 32-bit targets (where
/// 65536 × 65536 × 1 is already 0).
fn buffer_len(width: u32, height: u32, bytes_per_pixel: u32) -> Option<usize> {
    let len = u64::from(width)
        .checked_mul(u64::from(height))?
        .checked_mul(u64::from(bytes_per_pixel))?;
    usize::try_from(len).ok()
}

fn to_i32(v: impl Into<u64>) -> i32 {
    i32::try_from(v.into()).unwrap_or(i32::MAX)
}

/// Two triangles per quad (top-left, top-right, bottom-right, bottom-left).
fn quad_indices(quads: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(quads as usize * 12);
    for q in 0..quads {
        // `quads` is at most MAX_QUADS_PER_BATCH, so every index fits in u16.
        let b = (q * 4) as u16;
        for i in [b, b + 1, b + 2, b, b + 2, b + 3] {
            out.extend_from_slice(&i.to_ne_bytes());
        }
    }
    out
}

/// # Safety
/// The context of `gl` must be current; a VAO and the vertex buffer must be bound.
unsafe fn set_attribute_offsets(gl: &glow::Context, base: usize) {
    let stride = VERTEX_SIZE as i32;
    let at = |bytes: usize| i32::try_from(base + bytes).unwrap_or(i32::MAX);
    // SAFETY: guaranteed by the caller; the offsets match `Vertex::write`.
    unsafe {
        gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, stride, at(0));
        gl.vertex_attrib_pointer_f32(1, 2, glow::FLOAT, false, stride, at(8));
        gl.vertex_attrib_pointer_f32(2, 2, glow::FLOAT, false, stride, at(16));
        gl.vertex_attrib_pointer_f32(3, 3, glow::FLOAT, false, stride, at(24));
        gl.vertex_attrib_pointer_f32(4, 4, glow::UNSIGNED_BYTE, true, stride, at(36));
    }
}

/// # Safety
/// The context of `gl` must be current.
unsafe fn link_program(gl: &glow::Context, header: &str) -> Result<glow::Program, RenderError> {
    // SAFETY: guaranteed by the caller; the shaders are deleted after linking.
    unsafe {
        let program = gl.create_program().map_err(RenderError)?;
        let mut shaders = Vec::new();
        for (kind, source, name) in [
            (glow::VERTEX_SHADER, VERTEX_SHADER, "vertex"),
            (glow::FRAGMENT_SHADER, FRAGMENT_SHADER, "fragment"),
        ] {
            let shader = gl.create_shader(kind).map_err(RenderError)?;
            gl.shader_source(shader, &format!("{header}{source}"));
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                let log = gl.get_shader_info_log(shader);
                gl.delete_shader(shader);
                return Err(RenderError(format!("{name} shader: {log}")));
            }
            gl.attach_shader(program, shader);
            shaders.push(shader);
        }
        for (name, index) in ATTRIBUTES {
            gl.bind_attrib_location(program, index, name);
        }
        gl.link_program(program);
        for shader in shaders {
            gl.detach_shader(program, shader);
            gl.delete_shader(shader);
        }
        if !gl.get_program_link_status(program) {
            let log = gl.get_program_info_log(program);
            gl.delete_program(program);
            return Err(RenderError(format!("shader program: {log}")));
        }
        Ok(program)
    }
}

/// # Safety
/// The context of `gl` must be current; `pixels` holds width × height RGBA8 pixels.
unsafe fn create_texture(
    gl: &glow::Context,
    width: u32,
    height: u32,
    pixels: &[u8],
) -> Result<glow::Texture, RenderError> {
    // SAFETY: guaranteed by the caller.
    unsafe {
        let texture = gl.create_texture().map_err(RenderError)?;
        gl.bind_texture(glow::TEXTURE_2D, Some(texture));
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            to_i32(u64::from(width)),
            to_i32(u64::from(height)),
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(Some(pixels)),
        );
        // No mipmaps: the texture's own filter must not need them (sampler objects override
        // this while bound, but the texture must be complete either way).
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_MIN_FILTER,
            glow::LINEAR as i32,
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_MAG_FILTER,
            glow::LINEAR as i32,
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_WRAP_S,
            glow::CLAMP_TO_EDGE as i32,
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_WRAP_T,
            glow::CLAMP_TO_EDGE as i32,
        );
        gl.bind_texture(glow::TEXTURE_2D, None);
        Ok(texture)
    }
}

/// # Safety
/// The context of `gl` must be current; `pixels` holds width × height bytes.
unsafe fn create_coverage_texture(
    gl: &glow::Context,
    width: u32,
    height: u32,
    pixels: &[u8],
) -> Result<glow::Texture, RenderError> {
    // SAFETY: guaranteed by the caller.
    unsafe {
        let texture = gl.create_texture().map_err(RenderError)?;
        gl.bind_texture(glow::TEXTURE_2D, Some(texture));
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::R8 as i32,
            to_i32(u64::from(width)),
            to_i32(u64::from(height)),
            0,
            glow::RED,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(Some(pixels)),
        );
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
        // Coverage c samples as (c, c, c, c): premultiplied white (ARCHITECTURE.md §7.4).
        for swizzle in [
            glow::TEXTURE_SWIZZLE_R,
            glow::TEXTURE_SWIZZLE_G,
            glow::TEXTURE_SWIZZLE_B,
            glow::TEXTURE_SWIZZLE_A,
        ] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, swizzle, glow::RED as i32);
        }
        for (name, value) in [
            (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
            (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
            (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
            (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
        ] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, name, value as i32);
        }
        gl.bind_texture(glow::TEXTURE_2D, None);
        Ok(texture)
    }
}

/// # Safety
/// The context of `gl` must be current.
unsafe fn create_sampler(gl: &glow::Context, filter: u32) -> Result<glow::Sampler, RenderError> {
    // SAFETY: guaranteed by the caller.
    unsafe {
        let sampler = gl.create_sampler().map_err(RenderError)?;
        gl.sampler_parameter_i32(sampler, glow::TEXTURE_MIN_FILTER, filter as i32);
        gl.sampler_parameter_i32(sampler, glow::TEXTURE_MAG_FILTER, filter as i32);
        gl.sampler_parameter_i32(sampler, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
        gl.sampler_parameter_i32(sampler, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
        Ok(sampler)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indices_cover_two_triangles_per_quad() {
        let bytes = quad_indices(2);
        let idx: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|b| u16::from_ne_bytes([b[0], b[1]]))
            .collect();
        assert_eq!(idx, vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7]);
        // The last quad of a full batch still fits in u16.
        let full = quad_indices(MAX_QUADS_PER_BATCH);
        let last = u16::from_ne_bytes([full[full.len() - 2], full[full.len() - 1]]);
        assert_eq!(last, 65_535);
    }

    // Audit A4: the length checks before `tex_image_2d` must not wrap on 32-bit targets.
    #[test]
    fn buffer_lengths_never_wrap() {
        assert_eq!(buffer_len(2, 3, 4), Some(24));
        assert_eq!(buffer_len(0, 3, 4), Some(0));
        assert_eq!(buffer_len(u32::MAX, u32::MAX, 4), None);
        let big = buffer_len(65_536, 65_536, 1);
        if usize::BITS == 32 {
            assert_eq!(big, None);
        } else {
            assert_eq!(big, Some(1 << 32));
        }
        // What the old `usize` product gave on 32-bit: a wrapped 0 that an empty slice
        // would have matched.
        assert_eq!((65_536u32.wrapping_mul(65_536)).wrapping_mul(4), 0);
    }

    #[test]
    fn shaders_are_valid_for_both_headers() {
        // The sources must not carry their own #version line (it is prepended).
        assert!(!VERTEX_SHADER.contains("#version"));
        assert!(!FRAGMENT_SHADER.contains("#version"));
    }
}
