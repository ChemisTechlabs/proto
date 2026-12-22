//! Image asset resolution, loading and fit geometry for `image` nodes
//! (issue #36).
//!
//! Locked decisions (task #36):
//!
//! - `image.src` resolves against the project's `assets_root` ONLY. Any
//!   other form — an absolute path, a URL/scheme spelling, a path escaping
//!   the root — produces a diagnostic, never a fetch. The asset-registry
//!   storage envelope (`database/schema/asset.surql`) is not implemented
//!   yet; the canvas reads the asset files directly from the project
//!   directory.
//! - PNG and JPEG only. Any other format produces a diagnostic.
//! - Unresolvable/missing/unsupported/undecodable sources keep the
//!   identified placeholder + diagnostic; a resolvable image paints.
//!
//! The pure geometry (source-crop clamping, object-fit destination math,
//! the `paint_image` screen mapping) lives here so it is unit-testable
//! without a window; [`super::frame_plan::plan_image`] owns the diagnostics
//! and [`super::custom_canvas`] owns the paint emission.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use gpui_kit::{Bounds, Image, ImageFormat, Pixels, RenderImage, SvgRenderer, point, px, size};

use super::diagnostics::DiagnosticKind;
use crate::primitives::ObjectFit;

/// Why an image source did not load. `kind` maps straight onto the render
/// diagnostic the planner records; `message` is the human-readable reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageLoadError {
    pub kind: DiagnosticKind,
    pub message: String,
}

impl ImageLoadError {
    fn new(kind: DiagnosticKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

/// Validate and normalize one `image.src` as a RELATIVE path inside the
/// assets root. Pure (no filesystem): rejects empty srcs, absolute paths,
/// URL/scheme spellings and any `..` walk that would escape the root;
/// resolves interior `.`/`..` segments lexically. Returns the normalized
/// relative path.
pub fn validate_src(src: &str) -> Result<PathBuf, ImageLoadError> {
    let invalid = |reason: &str| {
        ImageLoadError::new(
            DiagnosticKind::InvalidImageSrc,
            format!(
                "image src '{src}' {reason}; src resolves against the project assets_root only"
            ),
        )
    };
    if src.is_empty() {
        return Err(invalid("is empty"));
    }
    // URL/scheme spellings (`https://…`, `data:…`, and Windows drive
    // prefixes like `C:`) are never fetched or read.
    let scheme_like = src.contains("://")
        || src.find(':').is_some_and(|i| {
            i > 0
                && src[..i]
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        });
    if scheme_like {
        return Err(invalid("is a URL/scheme spelling"));
    }
    let path = Path::new(src);
    if path.is_absolute() || src.starts_with('/') || src.starts_with('\\') {
        return Err(invalid("is an absolute path"));
    }
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::Normal(part) => normalized.push(part),
            Component::ParentDir => {
                if !normalized.pop() {
                    return Err(invalid("escapes the assets root"));
                }
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(invalid("is an absolute path"));
            }
        }
    }
    if normalized.as_os_str().is_empty() {
        return Err(invalid("names no file"));
    }
    Ok(normalized)
}

/// The paintable format of an asset path: PNG and JPEG only (locked
/// decision); anything else is an `UnsupportedImageFormat` error. Pure.
pub fn image_format_for(path: &Path) -> Result<ImageFormat, ImageLoadError> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" => Ok(ImageFormat::Png),
        "jpg" | "jpeg" => Ok(ImageFormat::Jpeg),
        _ => Err(ImageLoadError::new(
            DiagnosticKind::UnsupportedImageFormat,
            format!(
                "image asset '{}' has unsupported format '{ext}'; only PNG and JPEG paint",
                path.display()
            ),
        )),
    }
}

/// Resolve one `image.src` to a canonical asset file inside `assets_root`
/// plus its format. Existence and the symlink-escape check go through
/// `canonicalize`: a missing file (or a missing assets root) is
/// `MissingImageAsset`; a resolved path outside the canonical root (a
/// symlink escape) is `InvalidImageSrc`.
pub fn resolve_asset_path(
    assets_root: Option<&Path>,
    src: &str,
) -> Result<(PathBuf, ImageFormat), ImageLoadError> {
    let rel = validate_src(src)?;
    let format = image_format_for(&rel)?;
    let Some(root) = assets_root else {
        return Err(ImageLoadError::new(
            DiagnosticKind::InvalidImageSrc,
            format!(
                "image src '{src}' cannot resolve: the open project has no assets root available"
            ),
        ));
    };
    let canon_root = root.canonicalize().map_err(|_| {
        ImageLoadError::new(
            DiagnosticKind::MissingImageAsset,
            format!("assets root '{}' does not exist", root.display()),
        )
    })?;
    let canon = root.join(&rel).canonicalize().map_err(|_| {
        ImageLoadError::new(
            DiagnosticKind::MissingImageAsset,
            format!("image asset '{src}' not found under the assets root"),
        )
    })?;
    if !canon.starts_with(&canon_root) {
        return Err(ImageLoadError::new(
            DiagnosticKind::InvalidImageSrc,
            format!("image src '{src}' escapes the assets root"),
        ));
    }
    if !canon.is_file() {
        return Err(ImageLoadError::new(
            DiagnosticKind::MissingImageAsset,
            format!("image asset '{src}' is not a file"),
        ));
    }
    Ok((canon, format))
}

/// A decoded image ready for `Window::paint_image`, with its intrinsic
/// size in image px.
#[derive(Debug, Clone)]
pub struct LoadedImage {
    pub render: Arc<RenderImage>,
    /// Intrinsic `(width, height)` in image px.
    pub size: (f32, f32),
}

/// Unique id source for the decoded `Image` envelopes (the id is part of
/// gpui's image identity; the decode cache keeps it stable per file).
fn next_image_id() -> u64 {
    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    NEXT_ID.fetch_add(1, Ordering::SeqCst)
}

/// The decode cache key: canonical path + mtime + length, so an edited
/// asset re-decodes while unchanged files decode once per thread.
type CacheKey = (PathBuf, Option<std::time::SystemTime>, u64);

fn decode_cache() -> &'static std::sync::Mutex<HashMap<CacheKey, LoadedImage>> {
    static CACHE: OnceLock<std::sync::Mutex<HashMap<CacheKey, LoadedImage>>> = OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

/// Read and decode one asset file (PNG/JPEG) into a [`LoadedImage`].
/// Decoding goes through gpui's own `Image::to_image_data` (the same path
/// the `img()` element's asset loader takes), so PNG/JPEG semantics —
/// including EXIF orientation — match the ecosystem element. Results are
/// cached per (path, mtime, len); the cache is process-global and
/// unbounded (prototype scope — a registry with eviction is future work).
pub fn load_image(path: &Path, format: ImageFormat) -> Result<LoadedImage, ImageLoadError> {
    let meta = std::fs::metadata(path).map_err(|_| {
        ImageLoadError::new(
            DiagnosticKind::MissingImageAsset,
            format!("image asset '{}' is not readable", path.display()),
        )
    })?;
    let key: CacheKey = (path.to_path_buf(), meta.modified().ok(), meta.len());
    if let Ok(cache) = decode_cache().lock()
        && let Some(hit) = cache.get(&key)
    {
        return Ok(hit.clone());
    }
    let bytes = std::fs::read(path).map_err(|_| {
        ImageLoadError::new(
            DiagnosticKind::MissingImageAsset,
            format!("image asset '{}' is not readable", path.display()),
        )
    })?;
    let image = Image {
        format,
        bytes,
        id: next_image_id(),
    };
    // The SVG renderer is only consulted for SVG sources; PNG/JPEG decode
    // never touches it, so a null asset source is sufficient.
    let render = image
        .to_image_data(SvgRenderer::new(Arc::new(())))
        .map_err(|e| {
            ImageLoadError::new(
                DiagnosticKind::ImageDecodeFailed,
                format!("image asset '{}' failed to decode: {e}", path.display()),
            )
        })?;
    let size = render.size(0);
    let loaded = LoadedImage {
        render,
        size: (size.width.0 as f32, size.height.0 as f32),
    };
    if let Ok(mut cache) = decode_cache().lock() {
        cache.insert(key, loaded.clone());
    }
    Ok(loaded)
}

/// Clamp a declared `crop` rect (image px) to the image bounds. Returns
/// the applied source region and whether the declared crop was ALTERED
/// (clamped or ignored) — the planner records an `InvalidImageCrop`
/// diagnostic whenever `altered` is true: declared values are never
/// altered silently. A degenerate crop (non-positive size, non-finite
/// values, or no intersection with the image) is ignored entirely and the
/// full image paints.
pub fn clamp_crop(
    crop: Option<(f32, f32, f32, f32)>,
    image_size: (f32, f32),
) -> ((f32, f32, f32, f32), bool) {
    let (iw, ih) = image_size;
    let full = (0.0, 0.0, iw, ih);
    let Some((cx, cy, cw, ch)) = crop else {
        return (full, false);
    };
    if !cx.is_finite()
        || !cy.is_finite()
        || !cw.is_finite()
        || !ch.is_finite()
        || cw <= 0.0
        || ch <= 0.0
    {
        return (full, true);
    }
    let x0 = cx.max(0.0);
    let y0 = cy.max(0.0);
    let x1 = (cx + cw).min(iw);
    let y1 = (cy + ch).min(ih);
    if x1 <= x0 || y1 <= y0 {
        return (full, true);
    }
    let applied = (x0, y0, x1 - x0, y1 - y0);
    (applied, applied != (cx, cy, cw, ch))
}

/// The object-fit destination rect of the source region within the box,
/// in box units, relative to the box origin: `(x, y, width, height)`.
///
/// - `fill` stretches the source region to the box (per-axis scales).
/// - `contain` scales uniformly to fit inside the box.
/// - `cover` scales uniformly to cover the box (overflow is clipped by
///   the caller's mask).
/// - `none` paints at intrinsic size: `image_px_scale` converts image px
///   to box units (the canvas zoom at paint time).
/// - `scale-down` is `contain` or `none`, whichever is smaller.
///
/// `position` is the focal point in image px: the painted region aligns
/// so the focal point sits at the same RELATIVE position inside the box
/// as inside the source region (CSS `object-position` with the fraction
/// `focal / source`); the default is the source region's center. The
/// fraction is not clamped — a focal point outside the source region
/// extrapolates the alignment, like CSS percentages outside 0–100%.
pub fn fit_dest_rect(
    fit: ObjectFit,
    position: Option<(f32, f32)>,
    source: (f32, f32, f32, f32),
    box_size: (f32, f32),
    image_px_scale: f32,
) -> (f32, f32, f32, f32) {
    let (sx0, sy0, sw, sh) = source;
    let bw = if box_size.0.is_finite() {
        box_size.0.max(0.0)
    } else {
        0.0
    };
    let bh = if box_size.1.is_finite() {
        box_size.1.max(0.0)
    } else {
        0.0
    };
    if sw <= 0.0 || sh <= 0.0 || !sw.is_finite() || !sh.is_finite() {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let scale = if image_px_scale.is_finite() {
        image_px_scale.max(0.0)
    } else {
        0.0
    };
    let (dw, dh) = match fit {
        ObjectFit::Fill => (bw, bh),
        ObjectFit::Contain => {
            let s = (bw / sw).min(bh / sh);
            (sw * s, sh * s)
        }
        ObjectFit::Cover => {
            let s = (bw / sw).max(bh / sh);
            (sw * s, sh * s)
        }
        ObjectFit::None => (sw * scale, sh * scale),
        ObjectFit::ScaleDown => {
            let s = (bw / sw).min(bh / sh).min(scale);
            (sw * s, sh * s)
        }
    };
    let (fx, fy) = position.unwrap_or((sx0 + sw / 2.0, sy0 + sh / 2.0));
    let frac_x = {
        let f = (fx - sx0) / sw;
        if f.is_finite() { f } else { 0.5 }
    };
    let frac_y = {
        let f = (fy - sy0) / sh;
        if f.is_finite() { f } else { 0.5 }
    };
    ((bw - dw) * frac_x, (bh - dh) * frac_y, dw, dh)
}

/// The screen geometry of one `Window::paint_image` call: the FULL
/// image's destination rect (positioned so the source region lands on
/// `dest`) and the clip mask (the box intersected with the dest rect —
/// the crop clip). All values are absolute screen px; `dest` is relative
/// to the box origin, in screen px.
pub fn image_paint_geometry(
    source: (f32, f32, f32, f32),
    image_size: (f32, f32),
    dest: (f32, f32, f32, f32),
    box_screen: Bounds<Pixels>,
) -> (Bounds<Pixels>, Bounds<Pixels>) {
    let (sx0, sy0, sw, sh) = source;
    let (dx, dy, dw, dh) = dest;
    let sx = if sw > 0.0 { dw / sw } else { 0.0 };
    let sy = if sh > 0.0 { dh / sh } else { 0.0 };
    let origin_x = box_screen.origin.x.as_f32();
    let origin_y = box_screen.origin.y.as_f32();
    let image_bounds = Bounds {
        origin: point(px(origin_x + dx - sx0 * sx), px(origin_y + dy - sy0 * sy)),
        size: size(px(image_size.0 * sx), px(image_size.1 * sy)),
    };
    let dest_screen = Bounds {
        origin: point(px(origin_x + dx), px(origin_y + dy)),
        size: size(px(dw), px(dh)),
    };
    (image_bounds, box_screen.intersect(&dest_screen))
}

/// The 4x2 RGBA PNG of the example fixture (left half red, right half
/// blue), as bytes — the same file as
/// `examples/image_gallery_proto/assets/stripe.png`. Shared by the canvas
/// test modules that need a real decodable image without touching disk
/// fixtures.
#[cfg(test)]
pub(crate) const TEST_PNG_BYTES: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 4, 0, 0, 0, 2, 8, 6, 0,
    0, 0, 127, 168, 125, 99, 0, 0, 0, 25, 73, 68, 65, 84, 120, 156, 99, 252, 207, 192, 240, 159,
    129, 129, 129, 129, 17, 66, 49, 48, 129, 73, 36, 0, 0, 86, 41, 3, 2, 167, 16, 42, 112, 0, 0, 0,
    0, 73, 69, 78, 68, 174, 66, 96, 130,
];

#[cfg(test)]
mod tests {
    use super::*;

    // -- src validation --------------------------------------------------

    #[test]
    fn validate_src_accepts_plain_relative_paths() {
        assert_eq!(validate_src("logo.png").unwrap(), PathBuf::from("logo.png"));
        assert_eq!(
            validate_src("nested/dir/logo.png").unwrap(),
            PathBuf::from("nested/dir/logo.png")
        );
        // Interior dot segments normalize lexically.
        assert_eq!(
            validate_src("./logo.png").unwrap(),
            PathBuf::from("logo.png")
        );
        assert_eq!(
            validate_src("a/../logo.png").unwrap(),
            PathBuf::from("logo.png")
        );
    }

    #[test]
    fn validate_src_rejects_absolute_url_and_escaping_forms() {
        for src in [
            "",
            "/etc/passwd.png",
            "\\\\server\\share.png",
            "C:\\images\\logo.png",
            "https://example.com/logo.png",
            "http://example.com/logo.png",
            "data:image/png;base64,AAAA",
            "../logo.png",
            "a/../../logo.png",
            "..",
            ".",
        ] {
            let err = validate_src(src).unwrap_err();
            assert_eq!(err.kind, DiagnosticKind::InvalidImageSrc, "src: {src:?}");
        }
    }

    #[test]
    fn image_format_accepts_only_png_and_jpeg() {
        assert_eq!(
            image_format_for(Path::new("a.png")).unwrap(),
            ImageFormat::Png
        );
        assert_eq!(
            image_format_for(Path::new("a.PNG")).unwrap(),
            ImageFormat::Png
        );
        assert_eq!(
            image_format_for(Path::new("a.jpg")).unwrap(),
            ImageFormat::Jpeg
        );
        assert_eq!(
            image_format_for(Path::new("a.jpeg")).unwrap(),
            ImageFormat::Jpeg
        );
        for path in ["a.gif", "a.svg", "a.webp", "a.png.txt", "no-extension"] {
            let err = image_format_for(Path::new(path)).unwrap_err();
            assert_eq!(err.kind, DiagnosticKind::UnsupportedImageFormat, "{path}");
        }
    }

    // -- crop clamping ----------------------------------------------------

    #[test]
    fn clamp_crop_passes_through_an_inside_rect() {
        let (applied, altered) = clamp_crop(Some((1.0, 1.0, 2.0, 2.0)), (4.0, 4.0));
        assert_eq!(applied, (1.0, 1.0, 2.0, 2.0));
        assert!(!altered);
        let (full, altered) = clamp_crop(None, (4.0, 4.0));
        assert_eq!(full, (0.0, 0.0, 4.0, 4.0));
        assert!(!altered);
    }

    #[test]
    fn clamp_crop_clamps_partial_overlap_and_flags_it() {
        let (applied, altered) = clamp_crop(Some((-1.0, -1.0, 3.0, 3.0)), (4.0, 4.0));
        assert_eq!(applied, (0.0, 0.0, 2.0, 2.0));
        assert!(altered);
        let (applied, altered) = clamp_crop(Some((3.0, 3.0, 4.0, 4.0)), (4.0, 4.0));
        assert_eq!(applied, (3.0, 3.0, 1.0, 1.0));
        assert!(altered);
    }

    #[test]
    fn clamp_crop_ignores_degenerate_or_outside_rects() {
        for crop in [
            (10.0, 10.0, 2.0, 2.0),    // fully outside
            (1.0, 1.0, 0.0, 2.0),      // zero width
            (1.0, 1.0, 2.0, -1.0),     // negative height
            (f32::NAN, 0.0, 1.0, 1.0), // non-finite
        ] {
            let (applied, altered) = clamp_crop(Some(crop), (4.0, 4.0));
            assert_eq!(applied, (0.0, 0.0, 4.0, 4.0), "crop: {crop:?}");
            assert!(altered, "crop: {crop:?}");
        }
    }

    // -- fit math ---------------------------------------------------------

    /// The 4x2 test image: source region (0, 0, 4, 2).
    const SRC: (f32, f32, f32, f32) = (0.0, 0.0, 4.0, 2.0);

    #[test]
    fn fit_fill_stretches_to_the_box() {
        let dest = fit_dest_rect(ObjectFit::Fill, None, SRC, (8.0, 8.0), 1.0);
        assert_eq!(dest, (0.0, 0.0, 8.0, 8.0));
        // Position has no free space to distribute under fill.
        let dest = fit_dest_rect(ObjectFit::Fill, Some((0.0, 0.0)), SRC, (8.0, 8.0), 1.0);
        assert_eq!(dest, (0.0, 0.0, 8.0, 8.0));
    }

    #[test]
    fn fit_contain_scales_to_fit_and_centers_by_default() {
        // 4x2 source into an 8x8 box: scale 2 → 8x4, centered vertically.
        let dest = fit_dest_rect(ObjectFit::Contain, None, SRC, (8.0, 8.0), 1.0);
        assert_eq!(dest, (0.0, 2.0, 8.0, 4.0));
        // Into a wide box: scale limited by height.
        let dest = fit_dest_rect(ObjectFit::Contain, None, SRC, (16.0, 4.0), 1.0);
        assert_eq!(dest, (4.0, 0.0, 8.0, 4.0));
    }

    #[test]
    fn fit_cover_scales_to_cover_and_centers_by_default() {
        // 4x2 source into an 8x8 box: scale 4 → 16x8, centered horizontally.
        let dest = fit_dest_rect(ObjectFit::Cover, None, SRC, (8.0, 8.0), 1.0);
        assert_eq!(dest, (-4.0, 0.0, 16.0, 8.0));
    }

    #[test]
    fn fit_none_uses_the_image_px_scale() {
        // Intrinsic size at zoom 1, and scaled by the zoom at paint time.
        let dest = fit_dest_rect(ObjectFit::None, None, SRC, (8.0, 8.0), 1.0);
        assert_eq!(dest, (2.0, 3.0, 4.0, 2.0));
        let dest = fit_dest_rect(ObjectFit::None, None, SRC, (8.0, 8.0), 2.0);
        assert_eq!(dest, (0.0, 2.0, 8.0, 4.0));
    }

    #[test]
    fn fit_scale_down_picks_the_smaller_of_none_and_contain() {
        // Box smaller than the intrinsic size: contain wins.
        let dest = fit_dest_rect(ObjectFit::ScaleDown, None, SRC, (2.0, 2.0), 1.0);
        assert_eq!(dest, (0.0, 0.5, 2.0, 1.0));
        // Box larger: none wins (intrinsic size, centered).
        let dest = fit_dest_rect(ObjectFit::ScaleDown, None, SRC, (8.0, 8.0), 1.0);
        assert_eq!(dest, (2.0, 3.0, 4.0, 2.0));
    }

    #[test]
    fn fit_position_aligns_the_focal_point() {
        // Focal point at the source region's left edge: no horizontal free
        // space is distributed to the left under contain.
        let dest = fit_dest_rect(ObjectFit::Contain, Some((0.0, 1.0)), SRC, (16.0, 4.0), 1.0);
        assert_eq!(dest, (0.0, 0.0, 8.0, 4.0));
        // Focal point at the right edge: all free space goes left.
        let dest = fit_dest_rect(ObjectFit::Contain, Some((4.0, 1.0)), SRC, (16.0, 4.0), 1.0);
        assert_eq!(dest, (8.0, 0.0, 8.0, 4.0));
        // Under cover the same fractions distribute the OVERFLOW: focal at
        // the left edge keeps the left edge visible (offset 0).
        let dest = fit_dest_rect(ObjectFit::Cover, Some((0.0, 1.0)), SRC, (8.0, 8.0), 1.0);
        assert_eq!(dest, (0.0, 0.0, 16.0, 8.0));
        let dest = fit_dest_rect(ObjectFit::Cover, Some((4.0, 1.0)), SRC, (8.0, 8.0), 1.0);
        assert_eq!(dest, (-8.0, 0.0, 16.0, 8.0));
    }

    #[test]
    fn fit_dest_rect_guards_degenerate_input() {
        assert_eq!(
            fit_dest_rect(ObjectFit::Fill, None, (0.0, 0.0, 0.0, 2.0), (8.0, 8.0), 1.0),
            (0.0, 0.0, 0.0, 0.0)
        );
        // A non-finite box axis clamps to zero: the dest collapses to a
        // zero-size rect (paint_image early-returns on empty bounds).
        let dest = fit_dest_rect(ObjectFit::Contain, None, SRC, (f32::NAN, 8.0), 1.0);
        assert_eq!((dest.2, dest.3), (0.0, 0.0));
        assert!(dest.0.is_finite() && dest.1.is_finite());
    }

    // -- paint geometry ---------------------------------------------------

    #[test]
    fn paint_geometry_maps_the_full_image_around_the_source_region() {
        let box_screen = Bounds {
            origin: point(px(10.0), px(20.0)),
            size: size(px(8.0), px(8.0)),
        };
        // contain into 8x8: dest (0, 2, 8, 4) relative to the box origin.
        let dest = fit_dest_rect(ObjectFit::Contain, None, SRC, (8.0, 8.0), 1.0);
        let (image_bounds, clip) = image_paint_geometry(SRC, (4.0, 2.0), dest, box_screen);
        // The full image equals the source region here: it lands on dest.
        assert_eq!(image_bounds.origin, point(px(10.0), px(22.0)));
        assert_eq!(image_bounds.size, size(px(8.0), px(4.0)));
        assert_eq!(clip, image_bounds);
    }

    #[test]
    fn paint_geometry_offsets_the_full_image_by_the_crop() {
        let box_screen = Bounds {
            origin: point(px(0.0), px(0.0)),
            size: size(px(4.0), px(4.0)),
        };
        // Crop the left half (0,0,2,2) of the 4x2 image; fill a 4x4 box:
        // per-axis scale 2, so the FULL 4x2 image maps to 8x4 starting at
        // x = -0 (crop x0 = 0) — and a crop at x0 = 2 shifts it left.
        let dest = fit_dest_rect(ObjectFit::Fill, None, (2.0, 0.0, 2.0, 2.0), (4.0, 4.0), 1.0);
        assert_eq!(dest, (0.0, 0.0, 4.0, 4.0));
        let (image_bounds, clip) =
            image_paint_geometry((2.0, 0.0, 2.0, 2.0), (4.0, 2.0), dest, box_screen);
        // scale 2 per axis; full image origin x = 0 + 0 - 2*2 = -4.
        assert_eq!(image_bounds.origin, point(px(-4.0), px(0.0)));
        assert_eq!(image_bounds.size, size(px(8.0), px(4.0)));
        // The clip is the box intersected with the dest rect (the box).
        assert_eq!(clip, box_screen);
    }

    #[test]
    fn paint_geometry_clip_excludes_the_letterbox() {
        let box_screen = Bounds {
            origin: point(px(0.0), px(0.0)),
            size: size(px(8.0), px(8.0)),
        };
        // cover: dest overflows horizontally; the clip stays the box.
        let dest = fit_dest_rect(ObjectFit::Cover, None, SRC, (8.0, 8.0), 1.0);
        let (_image_bounds, clip) = image_paint_geometry(SRC, (4.0, 2.0), dest, box_screen);
        assert_eq!(clip, box_screen);
        // contain: dest is letterboxed; the clip excludes the free space.
        let dest = fit_dest_rect(ObjectFit::Contain, None, SRC, (8.0, 8.0), 1.0);
        let (_image_bounds, clip) = image_paint_geometry(SRC, (4.0, 2.0), dest, box_screen);
        assert_eq!(
            clip,
            Bounds {
                origin: point(px(0.0), px(2.0)),
                size: size(px(8.0), px(4.0)),
            }
        );
    }

    // -- loading ----------------------------------------------------------

    /// The shared tiny PNG bytes ([`TEST_PNG_BYTES`]).
    const TINY_PNG: &[u8] = TEST_PNG_BYTES;

    fn temp_dir(tag: &str) -> PathBuf {
        static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "proto-image-asset-{}-{tag}-{n}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn load_image_decodes_png_and_caches_per_file_state() {
        let dir = temp_dir("decode");
        let path = dir.join("stripe.png");
        std::fs::write(&path, TINY_PNG).unwrap();

        let loaded = load_image(&path, ImageFormat::Png).expect("decode png");
        assert_eq!(loaded.size, (4.0, 2.0));
        // Second load: same file state → the cached Arc is reused.
        let again = load_image(&path, ImageFormat::Png).expect("decode png again");
        assert!(Arc::ptr_eq(&loaded.render, &again.render));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_image_reports_missing_and_undecodable_files() {
        let dir = temp_dir("errors");
        let missing = load_image(&dir.join("nope.png"), ImageFormat::Png).unwrap_err();
        assert_eq!(missing.kind, DiagnosticKind::MissingImageAsset);

        let garbage = dir.join("garbage.png");
        std::fs::write(&garbage, b"this is not a png").unwrap();
        let err = load_image(&garbage, ImageFormat::Png).unwrap_err();
        assert_eq!(err.kind, DiagnosticKind::ImageDecodeFailed);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_asset_path_checks_existence_and_root_escape() {
        let dir = temp_dir("resolve");
        let root = dir.join("assets");
        std::fs::create_dir_all(root.join("nested")).unwrap();
        std::fs::write(root.join("nested/logo.png"), TINY_PNG).unwrap();
        std::fs::write(dir.join("outside.png"), TINY_PNG).unwrap();

        // A plain relative src resolves inside the root.
        let (path, format) =
            resolve_asset_path(Some(&root), "nested/logo.png").expect("resolve inside root");
        assert_eq!(format, ImageFormat::Png);
        assert!(path.starts_with(&root.canonicalize().unwrap()));

        // No assets root at all → InvalidImageSrc.
        let err = resolve_asset_path(None, "nested/logo.png").unwrap_err();
        assert_eq!(err.kind, DiagnosticKind::InvalidImageSrc);

        // Missing file → MissingImageAsset.
        let err = resolve_asset_path(Some(&root), "nested/missing.png").unwrap_err();
        assert_eq!(err.kind, DiagnosticKind::MissingImageAsset);

        // Unsupported format wins over existence (checked first).
        let err = resolve_asset_path(Some(&root), "nested/logo.gif").unwrap_err();
        assert_eq!(err.kind, DiagnosticKind::UnsupportedImageFormat);

        // Lexical escape → InvalidImageSrc (never touches the file).
        let err = resolve_asset_path(Some(&root), "../outside.png").unwrap_err();
        assert_eq!(err.kind, DiagnosticKind::InvalidImageSrc);

        // Symlink escape → InvalidImageSrc via the canonical check.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.join("outside.png"), root.join("link.png")).unwrap();
            let err = resolve_asset_path(Some(&root), "link.png").unwrap_err();
            assert_eq!(err.kind, DiagnosticKind::InvalidImageSrc);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
