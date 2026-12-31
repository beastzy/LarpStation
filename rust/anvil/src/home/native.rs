//! Platform font, image, and icon services. None of these APIs open a display.
use std::{
    ffi::{CStr, CString},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr,
};

use cairo::{Context, Format, ImageSurface};
use gio::{
    glib::{self, ffi::gpointer, gobject_ffi::GObject, translate::*},
    prelude::*,
};

#[link(name = "gtk-3")]
extern "C" {
    fn gtk_icon_theme_new() -> *mut GObject;
    fn gtk_icon_theme_set_custom_theme(theme: *mut GObject, name: *const std::ffi::c_char);
    fn gtk_icon_theme_append_search_path(theme: *mut GObject, path: *const std::ffi::c_char);
    fn gtk_icon_theme_lookup_icon(
        theme: *mut GObject,
        name: *const std::ffi::c_char,
        size: i32,
        flags: u32,
    ) -> *mut GObject;
    fn gtk_icon_info_get_filename(info: *mut GObject) -> *const std::ffi::c_char;
}

#[repr(C)]
struct SvgViewport {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[link(name = "rsvg-2")]
extern "C" {
    fn rsvg_handle_new_from_file(
        file: *const std::ffi::c_char,
        error: *mut *mut glib::ffi::GError,
    ) -> *mut GObject;
    fn rsvg_handle_render_document(
        handle: *mut GObject,
        cr: *mut cairo::ffi::cairo_t,
        viewport: *const SvgViewport,
        error: *mut *mut glib::ffi::GError,
    ) -> glib::ffi::gboolean;
}

pub(super) struct IconTheme(glib::Object);

impl IconTheme {
    pub(super) fn new() -> Self {
        // This is an independent theme object, with no GdkScreen or GTK widget.
        let theme: glib::Object = unsafe { from_glib_full(gtk_icon_theme_new()) };
        let source = gio::SettingsSchemaSource::default();
        if let Some(schema) = source.and_then(|source| source.lookup("org.gnome.desktop.interface", true)) {
            let settings = gio::Settings::new_full(&schema, None::<&gio::SettingsBackend>, None);
            let name = settings.string("icon-theme");
            if let Ok(name) = CString::new(name.as_str()) {
                unsafe { gtk_icon_theme_set_custom_theme(theme.as_ptr(), name.as_ptr()) };
            }
        }
        let mut dirs = vec![
            glib::user_data_dir().join("flatpak/exports/share"),
            PathBuf::from("/var/lib/flatpak/exports/share"),
        ];
        dirs.extend(glib::system_data_dirs());
        for dir in dirs {
            if let Ok(path) = CString::new(dir.join("icons").as_os_str().as_bytes()) {
                unsafe { gtk_icon_theme_append_search_path(theme.as_ptr(), path.as_ptr()) };
            }
        }
        Self(theme)
    }

    pub(super) fn path(&self, name: &str) -> Option<PathBuf> {
        let name = CString::new(name).ok()?;
        // GtkIconLookupFlags::FORCE_SIZE
        let info = unsafe { gtk_icon_theme_lookup_icon(self.0.as_ptr(), name.as_ptr(), 181, 1 << 4) };
        if info.is_null() {
            return None;
        }
        let info: glib::Object = unsafe { from_glib_full(info) };
        let filename = unsafe { gtk_icon_info_get_filename(info.as_ptr()) };
        if filename.is_null() {
            return None;
        }
        let filename = unsafe { CStr::from_ptr(filename) };
        Some(PathBuf::from(std::ffi::OsStr::from_bytes(filename.to_bytes())))
    }
}

fn trim_logo(art: image::RgbaImage) -> image::RgbaImage {
    let (width, height) = art.dimensions();
    let (mut left, mut top, mut right, mut bottom) = (width, height, 0, 0);
    for (x, y, pixel) in art.enumerate_pixels() {
        if pixel[3] > 8 {
            left = left.min(x);
            top = top.min(y);
            right = right.max(x + 1);
            bottom = bottom.max(y + 1);
        }
    }
    if left >= right || top >= bottom || (right - left, bottom - top) == (width, height) {
        return art;
    }
    image::imageops::crop_imm(&art, left, top, right - left, bottom - top).to_image()
}

#[test]
fn trim_only_transparent_steam_logo_margins() {
    let mut pixels = image::RgbaImage::new(30, 20);
    assert_eq!(trim_logo(pixels.clone()).dimensions(), (30, 20));
    pixels.put_pixel(1, 1, image::Rgba([255, 255, 255, 1]));
    pixels.put_pixel(10, 7, image::Rgba([255; 4]));
    pixels.put_pixel(24, 15, image::Rgba([255; 4]));
    assert_eq!(trim_logo(pixels).dimensions(), (15, 9));
}

pub(super) fn load_art(path: &Path) -> Option<ImageSurface> {
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("svg") || ext.eq_ignore_ascii_case("svgz"))
    {
        return load_svg(path);
    }
    let decoded = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?
        .into_rgba8();
    // Trim transparent Steam logo margins once on the artwork worker.
    let mut decoded = if path.file_name().is_some_and(|name| name == "logo.png"
        || name.as_encoded_bytes().ends_with(b"_logo.png")) {
        trim_logo(decoded)
    } else {
        decoded
    };
    if path.ends_with("assets/icons/game-library.png") {
        // The white glyph is baked onto a translucent tile. Recover its
        // antialiased coverage from the premultiplied red channel, where
        // the old background's red level is 24 out of 255.
        for pixel in decoded.chunks_exact_mut(4) {
            let red = (u32::from(pixel[0]) * u32::from(pixel[3]) + 127) / 255;
            let coverage = (red.saturating_sub(24) * 255 + 115) / 231;
            pixel.copy_from_slice(&[255, 255, 255, coverage as u8]);
        }
    }
    rgba_surface(decoded)
}

pub(super) fn rgba_surface(decoded: image::RgbaImage) -> Option<ImageSurface> {
    let (width, height) = decoded.dimensions();
    let stride = Format::ARgb32.stride_for_width(width).ok()?;
    let mut pixels = decoded.into_raw();
    // RGBA8 and Cairo ARGB32 both use four bytes per pixel. Reuse the
    // decoded storage and convert to native-endian, premultiplied color.
    for pixel in pixels.chunks_exact_mut(4) {
        let alpha = u32::from(pixel[3]);
        let premultiply = |component: u8| (u32::from(component) * alpha + 127) / 255;
        let argb = (alpha << 24)
            | (premultiply(pixel[0]) << 16)
            | (premultiply(pixel[1]) << 8)
            | premultiply(pixel[2]);
        pixel.copy_from_slice(&argb.to_ne_bytes());
    }
    ImageSurface::create_for_data(
        pixels,
        Format::ARgb32,
        width.try_into().ok()?,
        height.try_into().ok()?,
        stride,
    )
    .ok()
}

fn load_svg(path: &Path) -> Option<ImageSurface> {
    const SIZE: i32 = 181;
    let filename = CString::new(path.as_os_str().as_bytes()).ok()?;
    let svg = unsafe { rsvg_handle_new_from_file(filename.as_ptr(), ptr::null_mut()) };
    if svg.is_null() {
        return None;
    }
    let svg: glib::Object = unsafe { from_glib_full(svg) };
    let surface = ImageSurface::create(Format::ARgb32, SIZE, SIZE).ok()?;
    let cr = Context::new(&surface).ok()?;
    let viewport = SvgViewport {
        x: 0.0,
        y: 0.0,
        width: f64::from(SIZE),
        height: f64::from(SIZE),
    };
    let rendered =
        unsafe { rsvg_handle_render_document(svg.as_ptr(), cr.to_raw_none(), &viewport, ptr::null_mut()) };
    (rendered != 0).then_some(surface)
}

#[link(name = "pangocairo-1.0")]
extern "C" {
    fn pango_cairo_create_layout(cr: *mut cairo::ffi::cairo_t) -> *mut GObject;
    fn pango_cairo_show_layout(cr: *mut cairo::ffi::cairo_t, layout: *mut GObject);
}

#[repr(C)]
#[derive(Default)]
struct PangoRectangle {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

#[link(name = "pango-1.0")]
extern "C" {
    fn pango_layout_set_text(layout: *mut GObject, text: *const std::ffi::c_char, length: i32);
    fn pango_layout_get_extents(layout: *mut GObject, ink: *mut PangoRectangle, logical: *mut PangoRectangle);
    fn pango_layout_get_size(layout: *mut GObject, width: *mut i32, height: *mut i32);
    fn pango_layout_set_height(layout: *mut GObject, height: i32);
    fn pango_layout_set_width(layout: *mut GObject, width: i32);
    fn pango_layout_set_ellipsize(layout: *mut GObject, ellipsize: i32);
    fn pango_layout_set_wrap(layout: *mut GObject, wrap: i32);
    fn pango_layout_set_alignment(layout: *mut GObject, alignment: i32);
    fn pango_layout_get_baseline(layout: *mut GObject) -> i32;
    fn pango_layout_set_font_description(layout: *mut GObject, description: gpointer);
    fn pango_font_description_new() -> gpointer;
    fn pango_font_description_free(description: gpointer);
    fn pango_font_description_set_family(description: gpointer, family: *const std::ffi::c_char);
    fn pango_font_description_set_absolute_size(description: gpointer, size: f64);
    fn pango_font_description_set_weight(description: gpointer, weight: i32);
}

#[derive(Clone, Copy)]
pub(super) enum Align {
    Left,
    Center,
    Right,
}

const PANGO_SCALE: f64 = 1024.0;

fn text_layout(cr: &Context, value: &str, size: f64, weight: i32) -> glib::Object {
    let value = value.replace('\0', "");
    // Pango owns the layout and copies the font description and text.
    unsafe {
        let layout: glib::Object = from_glib_full(pango_cairo_create_layout(cr.to_raw_none()));
        let description = pango_font_description_new();
        pango_font_description_set_family(description, c"Inter, Cantarell, sans-serif".as_ptr());
        pango_font_description_set_absolute_size(description, size * PANGO_SCALE);
        pango_font_description_set_weight(description, weight);
        pango_layout_set_font_description(layout.as_ptr(), description);
        pango_font_description_free(description);
        pango_layout_set_text(layout.as_ptr(), value.as_ptr().cast(), value.len() as i32);
        layout
    }
}

pub(super) fn wrapped_label(
    cr: &Context,
    value: &str,
    (x, y): (f64, f64),
    width: f64,
    size: f64,
) -> f64 {
    bounded_label(cr, value, (x, y), width, size, 0)
}

pub(super) fn bounded_label(
    cr: &Context, value: &str, (x, y): (f64, f64), width: f64, size: f64, lines: i32,
) -> f64 {
    aligned_label(cr, value, (x - width / 2., y), width, size, lines, Align::Center)
}

pub(super) fn aligned_label(
    cr: &Context, value: &str, (left, y): (f64, f64), width: f64, size: f64, lines: i32, align: Align,
) -> f64 {
    let layout = text_layout(cr, value, size, 500);
    unsafe {
        if lines > 0 {
            pango_layout_set_height(layout.as_ptr(), -lines);
            pango_layout_set_ellipsize(layout.as_ptr(), 3);
        }
        pango_layout_set_width(layout.as_ptr(), (width * PANGO_SCALE) as i32);
        pango_layout_set_wrap(layout.as_ptr(), 2); // PANGO_WRAP_WORD_CHAR
        pango_layout_set_alignment(layout.as_ptr(), match align {
            Align::Left => 0, Align::Center => 1, Align::Right => 2,
        });
        let mut height = 0;
        pango_layout_get_size(layout.as_ptr(), ptr::null_mut(), &mut height);
        let top = y - f64::from(height) / PANGO_SCALE / 2.0;
        cr.set_source_rgb(1.0, 1.0, 1.0);
        cr.move_to(left, top);
        pango_cairo_show_layout(cr.to_raw_none(), layout.as_ptr());
        top
    }
}

// Center the visible glyphs, including descenders, on the animated tab outline.
pub(super) fn tab_label(
    cr: &Context, value: &str, (cx, cy): (f64, f64), size: f64, weight: i32,
    color: (f64, f64, f64),
) {
    let layout = text_layout(cr, value, size, weight);
    let mut ink = PangoRectangle::default();
    unsafe {
        pango_layout_get_extents(layout.as_ptr(), &mut ink, ptr::null_mut());
        cr.set_source_rgb(color.0, color.1, color.2);
        cr.move_to(
            cx - (f64::from(ink.x) + f64::from(ink.width) / 2.) / PANGO_SCALE,
            cy - (f64::from(ink.y) + f64::from(ink.height) / 2.) / PANGO_SCALE,
        );
        pango_cairo_show_layout(cr.to_raw_none(), layout.as_ptr());
    }
}

pub(super) fn label(
    cr: &Context,
    value: &str,
    (x, baseline): (f64, f64),
    size: f64,
    weight: i32,
    color: (f64, f64, f64),
    align: Align,
) {
    let layout = text_layout(cr, value, size, weight);
    unsafe {
        let mut width = 0;
        pango_layout_get_size(layout.as_ptr(), &mut width, ptr::null_mut());
        let width = f64::from(width) / PANGO_SCALE;
        let left = match align {
            Align::Left => x,
            Align::Center => x - width / 2.0,
            Align::Right => x - width,
        };
        let top = baseline - f64::from(pango_layout_get_baseline(layout.as_ptr())) / PANGO_SCALE;
        cr.set_source_rgb(color.0, color.1, color.2);
        cr.move_to(left, top);
        pango_cairo_show_layout(cr.to_raw_none(), layout.as_ptr());
    }
}

pub(super) fn game_summary(
    cr: &Context, value: &str, (x, y): (f64, f64), width: f64, size: f64,
) {
    let layout = text_layout(cr, value, size, 320);
    unsafe {
        pango_layout_set_width(layout.as_ptr(), (width * PANGO_SCALE) as i32);
        pango_layout_set_wrap(layout.as_ptr(), 2);
        pango_layout_set_ellipsize(layout.as_ptr(), 3);
        pango_layout_set_height(layout.as_ptr(), -2); // At most two lines
        cr.move_to(x, y);
        pango_cairo_show_layout(cr.to_raw_none(), layout.as_ptr());
    }
}

pub(super) fn carousel_title(
    cr: &Context,
    title: &str,
    (x, baseline): (f64, f64),
    width: f64,
    alpha: f64,
) {
    ellipsized(cr, title, (x, baseline), width, 46., 350, alpha);
}

pub(super) fn short_label(
    cr: &Context, title: &str, at: (f64, f64), width: f64, size: f64, weight: i32,
) {
    ellipsized(cr, title, at, width, size, weight, 1.);
}

pub(super) fn ellipsized(
    cr: &Context, title: &str, (x, baseline): (f64, f64), width: f64, size: f64, weight: i32, alpha: f64,
) {
    let layout = text_layout(cr, title, size, weight);
    unsafe {
        pango_layout_set_width(layout.as_ptr(), (width * PANGO_SCALE) as i32);
        pango_layout_set_ellipsize(layout.as_ptr(), 3); // PANGO_ELLIPSIZE_END
        let top = baseline - f64::from(pango_layout_get_baseline(layout.as_ptr())) / PANGO_SCALE;
        cr.set_source_rgba(1.0, 1.0, 1.0, alpha);
        cr.move_to(x, top);
        pango_cairo_show_layout(cr.to_raw_none(), layout.as_ptr());
    }
}
