//! Color emoji on Linux: Pango + Cairo draw them with the desktop's emoji font. Both come with
//! every GTK desktop and most KDE ones; they're loaded at run time, so the app still starts
//! without them (emoji are then drawn as monochrome glyphs).

use std::ffi::{c_char, c_double, c_int, c_uchar, c_void, CStr, CString};

type Ptr = *mut c_void;

struct Libs {
    surface_create: unsafe extern "C" fn(c_int, c_int, c_int) -> Ptr,
    surface_status: unsafe extern "C" fn(Ptr) -> c_int,
    surface_flush: unsafe extern "C" fn(Ptr),
    surface_data: unsafe extern "C" fn(Ptr) -> *mut c_uchar,
    surface_stride: unsafe extern "C" fn(Ptr) -> c_int,
    surface_destroy: unsafe extern "C" fn(Ptr),
    create: unsafe extern "C" fn(Ptr) -> Ptr,
    destroy: unsafe extern "C" fn(Ptr),
    set_rgb: unsafe extern "C" fn(Ptr, c_double, c_double, c_double),
    translate: unsafe extern "C" fn(Ptr, c_double, c_double),
    scale: unsafe extern "C" fn(Ptr, c_double, c_double),
    create_layout: unsafe extern "C" fn(Ptr) -> Ptr,
    show_layout: unsafe extern "C" fn(Ptr, Ptr),
    set_text: unsafe extern "C" fn(Ptr, *const c_char, c_int),
    set_font: unsafe extern "C" fn(Ptr, Ptr),
    pixel_size: unsafe extern "C" fn(Ptr, *mut c_int, *mut c_int),
    unknown_glyphs: unsafe extern "C" fn(Ptr) -> c_int,
    font_from_string: unsafe extern "C" fn(*const c_char) -> Ptr,
    font_set_size: unsafe extern "C" fn(Ptr, c_double),
    font_free: unsafe extern "C" fn(Ptr),
    unref: unsafe extern "C" fn(Ptr),
}

const PANGO_SCALE: f64 = 1024.0;
const ARGB32: c_int = 0;

fn libs() -> Option<&'static Libs> {
    static LIBS: std::sync::OnceLock<Option<Libs>> = std::sync::OnceLock::new();
    LIBS.get_or_init(|| unsafe { load() }).as_ref()
}

unsafe fn load() -> Option<Libs> {
    let open = |name: &CStr| Some(libc::dlopen(name.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL)).filter(|h| !h.is_null());
    let cairo = open(c"libcairo.so.2")?;
    let pango = open(c"libpango-1.0.so.0")?;
    let pangocairo = open(c"libpangocairo-1.0.so.0")?;
    let gobject = open(c"libgobject-2.0.so.0")?;
    // SAFETY: each field is declared with the C signature of the function it's loaded from.
    macro_rules! f {
        ($lib:expr, $name:literal) => {{
            let p = libc::dlsym($lib, $name.as_ptr());
            if p.is_null() {
                return None;
            }
            std::mem::transmute(p)
        }};
    }
    Some(Libs {
        surface_create: f!(cairo, c"cairo_image_surface_create"),
        surface_status: f!(cairo, c"cairo_surface_status"),
        surface_flush: f!(cairo, c"cairo_surface_flush"),
        surface_data: f!(cairo, c"cairo_image_surface_get_data"),
        surface_stride: f!(cairo, c"cairo_image_surface_get_stride"),
        surface_destroy: f!(cairo, c"cairo_surface_destroy"),
        create: f!(cairo, c"cairo_create"),
        destroy: f!(cairo, c"cairo_destroy"),
        set_rgb: f!(cairo, c"cairo_set_source_rgb"),
        translate: f!(cairo, c"cairo_translate"),
        scale: f!(cairo, c"cairo_scale"),
        create_layout: f!(pangocairo, c"pango_cairo_create_layout"),
        show_layout: f!(pangocairo, c"pango_cairo_show_layout"),
        set_text: f!(pango, c"pango_layout_set_text"),
        set_font: f!(pango, c"pango_layout_set_font_description"),
        pixel_size: f!(pango, c"pango_layout_get_pixel_size"),
        unknown_glyphs: f!(pango, c"pango_layout_get_unknown_glyphs_count"),
        font_from_string: f!(pango, c"pango_font_description_from_string"),
        font_set_size: f!(pango, c"pango_font_description_set_absolute_size"),
        font_free: f!(pango, c"pango_font_description_free"),
        unref: f!(gobject, c"g_object_unref"),
    })
}

/// `text` centred in a size[0] × size[1] image; None when no font has it.
pub fn render(text: &str, size: [u32; 2], fg: egui::Color32) -> Option<egui::ColorImage> {
    let l = libs()?;
    let [w, h] = size.map(|v| v.clamp(4, 512) as usize);
    let text = CString::new(text).ok()?;
    let mut px = vec![egui::Color32::TRANSPARENT; w * h];
    // SAFETY: plain Cairo / Pango calls; everything created here is released below, and the
    // pixels are read within the surface's stride × height before it's destroyed.
    unsafe {
        let surface = (l.surface_create)(ARGB32, w as c_int, h as c_int);
        if (l.surface_status)(surface) != 0 {
            (l.surface_destroy)(surface);
            return None;
        }
        let cr = (l.create)(surface);
        let layout = (l.create_layout)(cr);
        let font = (l.font_from_string)(c"Noto Color Emoji, emoji".as_ptr());
        (l.font_set_size)(font, w.min(h) as f64 * 0.8 * PANGO_SCALE);
        (l.set_font)(layout, font);
        (l.set_text)(layout, text.as_ptr(), -1);
        let (mut tw, mut th) = (0, 0);
        (l.pixel_size)(layout, &mut tw, &mut th);
        let known = (l.unknown_glyphs)(layout) == 0 && tw > 0 && th > 0;
        if known {
            // Emoji fonts are wider than their size: shrink to fit the cells.
            let k = (w as f64 / tw as f64).min(h as f64 / th as f64).min(1.0);
            (l.set_rgb)(cr, fg.r() as f64 / 255.0, fg.g() as f64 / 255.0, fg.b() as f64 / 255.0);
            (l.translate)(cr, (w as f64 - tw as f64 * k) / 2.0, (h as f64 - th as f64 * k) / 2.0);
            (l.scale)(cr, k, k);
            (l.show_layout)(cr, layout);
            (l.surface_flush)(surface);
            let (data, stride) = ((l.surface_data)(surface), (l.surface_stride)(surface) as usize);
            for (y, row) in px.chunks_exact_mut(w).enumerate() {
                let line = std::slice::from_raw_parts(data.add(y * stride).cast::<u32>(), w);
                for (out, &p) in row.iter_mut().zip(line) {
                    // Premultiplied ARGB in native byte order.
                    let [a, r, g, b] = p.to_be_bytes();
                    *out = egui::Color32::from_rgba_premultiplied(r, g, b, a);
                }
            }
        }
        (l.font_free)(font);
        (l.unref)(layout);
        (l.destroy)(cr);
        (l.surface_destroy)(surface);
        known.then(|| egui::ColorImage::new([w, h], px))
    }
}
