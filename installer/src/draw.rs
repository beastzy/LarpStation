use fontdue::{
    layout::{CoordinateSystem, Layout, LayoutSettings, TextStyle},
    Font, FontSettings,
};
use sdl2::{
    pixels::{Color, PixelFormatEnum},
    rect::Rect,
    render::{BlendMode, Texture, TextureCreator, WindowCanvas},
    video::WindowContext,
};
use std::collections::HashMap;
use tiny_skia::{FilterQuality, Paint, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform};

pub const WHITE: u32 = 0xf6f8ff;
pub const DIM: u32 = 0xb9c3d8;
pub const BLUE: u32 = 0x9ecfff;
pub const INK: u32 = 0x0b1222;
pub const LIGHT: usize = 0;
pub const NORMAL: usize = 1;
pub const MEDIUM: usize = 2;
pub const MONO: usize = 3;

pub struct Art<'a> {
    pub canvas: WindowCanvas,
    creator: &'a TextureCreator<WindowContext>,
    fonts: Vec<Font>,
    images: HashMap<String, Texture<'a>>,
    text: HashMap<(String, u32, usize), Texture<'a>>,
    pub dx: i32,
    pub opacity: f32,
    pub time: f32,
}

fn pixels<'a>(c: &'a TextureCreator<WindowContext>, w: u32, h: u32, data: &[u8]) -> Texture<'a> {
    let mut tex = c
        .create_texture_static(PixelFormatEnum::RGBA32, w, h)
        .unwrap();
    tex.update(None, data, w as usize * 4).unwrap();
    tex.set_blend_mode(BlendMode::Blend);
    tex
}

fn upload<'a>(c: &'a TextureCreator<WindowContext>, mut p: Pixmap) -> Texture<'a> {
    for px in p.data_mut().chunks_exact_mut(4) {
        let alpha = px[3] as u32;
        if alpha != 0 && alpha != 255 {
            for n in &mut px[..3] {
                *n = ((*n as u32 * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
    pixels(c, p.width(), p.height(), p.data())
}

// SDL samples only four texels per pixel. Pre-filter the controller once on
// smaller displays so thin button symbols stay smooth as the artwork moves.
fn half_size(src: &Pixmap) -> Pixmap {
    let mut dst = Pixmap::new(src.width() / 2, src.height() / 2).unwrap();
    let paint = PixmapPaint {
        quality: FilterQuality::Bilinear,
        ..Default::default()
    };
    dst.draw_pixmap(
        0,
        0,
        src.as_ref(),
        &paint,
        Transform::from_scale(0.5, 0.5),
        None,
    );
    dst
}

fn glyphs<'a>(
    c: &'a TextureCreator<WindowContext>,
    fonts: &[Font],
    text: &str,
    size: u32,
    face: usize,
) -> Texture<'a> {
    let mut layout = Layout::new(CoordinateSystem::PositiveYDown);
    layout.reset(&LayoutSettings::default());
    layout.append(fonts, &TextStyle::new(text, size as f32, face));
    let w = layout
        .glyphs()
        .iter()
        .map(|g| g.x as usize + g.width)
        .max()
        .unwrap_or(0)
        + 3;
    let h = layout.height().ceil() as usize + 3;
    let mut data = vec![0; w * h * 4];
    for g in layout.glyphs() {
        let (_, mask) = fonts[face].rasterize_config(g.key);
        for (i, a) in mask.into_iter().enumerate() {
            let x = i % g.width + g.x.max(0.) as usize;
            let y = i / g.width + g.y.max(0.) as usize;
            if y < h && x < w {
                let j = (y * w + x) * 4;
                let alpha = data[j + 3].max(a);
                data[j..j + 4].copy_from_slice(&[255, 255, 255, alpha]);
            }
        }
    }
    pixels(c, w as u32, h as u32, &data)
}

fn stamp(canvas: &mut WindowCanvas, tex: &mut Texture<'_>, r: Rect, color: u32, alpha: u8) {
    tex.set_color_mod((color >> 16) as u8, (color >> 8) as u8, color as u8);
    tex.set_alpha_mod(alpha);
    let _ = canvas.copy(tex, None, r);
}
fn shape(w: u32, h: u32, r: f32, stroke: f32) -> Pixmap {
    let mut p = Pixmap::new(w, h).unwrap();
    let mut paint = Paint::default();
    paint.set_color_rgba8(255, 255, 255, 255);
    let mut path = PathBuilder::new();
    let (x, y) = (w as f32, h as f32);
    let q = r * 0.448;
    let a = stroke / 2.;
    path.move_to(r, a);
    path.line_to(x - r, a);
    path.cubic_to(x - q, a, x - a, q, x - a, r);
    path.line_to(x - a, y - r);
    path.cubic_to(x - a, y - q, x - q, y - a, x - r, y - a);
    path.line_to(r, y - a);
    path.cubic_to(q, y - a, a, y - q, a, y - r);
    path.line_to(a, r);
    path.cubic_to(a, q, q, a, r, a);
    let path = path.finish().unwrap();
    if stroke > 0. {
        p.stroke_path(
            &path,
            &paint,
            &Stroke {
                width: stroke,
                ..Default::default()
            },
            Transform::identity(),
            None,
        );
    } else {
        p.fill_path(
            &path,
            &paint,
            Default::default(),
            Transform::identity(),
            None,
        );
    }
    p
}

impl<'a> Art<'a> {
    pub fn new(mut canvas: WindowCanvas, creator: &'a TextureCreator<WindowContext>) -> Self {
        canvas.set_blend_mode(BlendMode::Blend);
        canvas.set_logical_size(1920, 1080).unwrap();
        let mut images = HashMap::new();
        for key in [
            "mark",
            "home-mark",
            "pad",
            "library-wave",
            "settings_startup_gradient",
            "steam",
            "spotify",
            "red",
            "badge0",
            "badge1",
            "badge2",
        ] {
            let mut p = Pixmap::load_png(format!("ui/{key}.png")).unwrap();
            if key == "pad"
                && canvas
                    .output_size()
                    .is_ok_and(|(w, h)| w <= 2048 || h <= 1152)
            {
                p = half_size(&p);
            }
            images.insert(key.to_string(), upload(creator, p));
        }
        for (name, w, h, r, width) in [
            ("pill", 570, 86, 43., 0.),
            ("focus", 592, 108, 54., 3.8),
            ("dot", 96, 96, 48., 0.),
            ("ring", 48, 48, 24., 1.5),
            ("key", 85, 47, 13., 2.),
            ("panel", 1640, 824, 34., 0.),
            ("logo", 420, 420, 100., 0.),
        ] {
            images.insert(name.to_string(), upload(creator, shape(w, h, r, width)));
        }
        let mut glow = vec![];
        for y in -256..256 {
            for x in -256..256 {
                let t = (1. - ((x * x + y * y) as f32).sqrt() / 256.).max(0.);
                glow.extend([255, 255, 255, (255. * t * t * (3. - 2. * t)) as u8]);
            }
        }
        images.insert("glow".into(), pixels(creator, 512, 512, &glow));
        let fonts = [
            "NotoSans-Light",
            "NotoSans-Regular",
            "NotoSans-Medium",
            "NotoSansMono-Regular",
        ]
        .iter()
        .map(|name| {
            Font::from_bytes(
                std::fs::read(format!("ui/{name}.ttf")).unwrap(),
                FontSettings::default(),
            )
            .unwrap()
        })
        .collect();
        Self {
            canvas,
            creator,
            images,
            text: HashMap::new(),
            fonts,
            dx: 0,
            opacity: 1.,
            time: 0.,
        }
    }

    pub fn fill(&mut self, x: i32, y: i32, w: u32, h: u32, color: u32, a: u8) {
        if w == 0 || h == 0 {
            return;
        }
        self.canvas.set_draw_color(Color::RGBA(
            (color >> 16) as u8,
            (color >> 8) as u8,
            color as u8,
            (self.opacity * a as f32) as u8,
        ));
        let _ = self.canvas.fill_rect(Rect::new(x + self.dx, y, w, h));
    }
    pub fn img(&mut self, key: &str, x: i32, y: i32, w: u32, h: u32, color: u32, a: u8) {
        stamp(
            &mut self.canvas,
            self.images.get_mut(key).unwrap(),
            Rect::new(x + self.dx, y, w, h),
            color,
            (self.opacity * a as f32) as u8,
        );
    }
    pub fn at(&mut self, key: &str, x: i32, y: i32, w: u32, h: u32, color: u32, a: u8) {
        self.img(key, x - w as i32 / 2, y - h as i32 / 2, w, h, color, a);
    }
    pub fn label(
        &mut self,
        s: &str,
        x: i32,
        y: i32,
        size: u32,
        face: usize,
        color: u32,
        center: bool,
        max: u32,
    ) {
        if s.is_empty() {
            return;
        }
        if self.text.len() > 260 {
            self.text.clear();
        }
        let tex = self
            .text
            .entry((s.to_string(), size, face))
            .or_insert_with(|| glyphs(self.creator, &self.fonts, s, size, face));
        let meta = tex.query();
        let w = meta.width.min(max);
        let h = meta.height * w / meta.width;
        stamp(
            &mut self.canvas,
            tex,
            Rect::new(
                x + self.dx - if center { w as i32 / 2 } else { 0 },
                y - h as i32 / 2,
                w,
                h,
            ),
            color,
            (self.opacity * 255.) as u8,
        );
    }
    pub fn left(&mut self, s: &str, x: i32, y: i32, size: u32, face: usize, color: u32) {
        self.label(s, x, y, size, face, color, false, 1640)
    }
    pub fn center(&mut self, s: &str, x: i32, y: i32, size: u32, face: usize, color: u32) {
        self.label(s, x, y, size, face, color, true, 1630)
    }
    pub fn button(&mut self, s: &str, x: i32, y: i32, active: bool) {
        if active {
            let pulse = (self.time * 2.3).sin();
            self.at("glow", x, y, 845, 218, 0x95bdfa, 38);
            self.at("focus", x, y, 592, 108, WHITE, (185. + 60. * pulse) as u8);
        }
        self.at(
            "pill",
            x,
            y,
            570,
            86,
            if active { WHITE } else { 0xa6b2ca },
            if active { 250 } else { 38 },
        );
        self.label(
            s,
            x,
            y - 1,
            31,
            if active { MEDIUM } else { NORMAL },
            if active { INK } else { WHITE },
            true,
            508,
        );
    }
    pub fn backdrop(&mut self, t: f32, still: bool) {
        self.time = if still { 0. } else { t };
        self.opacity = 1.;
        self.dx = 0;
        self.canvas.set_draw_color(Color::RGB(4, 8, 17));
        self.canvas.clear();
        self.img("settings_startup_gradient", 0, 0, 1920, 1080, 0xe2ebff, 255);
        self.img("library-wave", 0, 0, 1920, 1080, 0xd7ecff, 104);
        self.at("glow", 1540, 415, 1750, 1740, 0x285db5, 42);
        for i in 0..94 {
            let x = ((i * 1709 + 82) % 1920) as f32;
            let phase = (i * 53) as f32;
            let wave = phase + self.time * (0.15 + (i % 5) as f32 * 0.038);
            let y = ((i * i * 421 + 41 * i) % 1090) as f32 + wave.sin() * 18.;
            let x = x + wave.cos() * 16.;
            let r = if i % 11 == 0 { 9 } else { 2 + i % 3 };
            let color = if i % 6 == 0 { 0xffc599 } else { 0xc6e1ff };
            let a = (53. + 37. * (wave * 1.7).cos()) as u8;
            self.at("glow", x as i32, y as i32, r * 4, r * 4, color, a / 2);
            self.at("dot", x as i32, y as i32, r, r, color, a);
        }
    }
}
