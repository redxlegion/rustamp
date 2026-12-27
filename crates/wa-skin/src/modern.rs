//! Modern (WasabiXML) skin assembly — static subset.
//!
//! A modern skin declares a window in `skin.xml`, whose XML file declares a
//! `<Background>` (and optionally static `<Image>` elements). The parser is
//! tolerant: unknown elements and attributes are recorded as defects, never
//! executed; scripts (`<Script>`, `<Scripts>`, `.m` files) are detected and
//! ignored. Only one window is read, and only one background is used.

use std::collections::BTreeMap;

use roxmltree::Document;

use crate::bitmap::{MAX_DIMENSION, MAX_SKIN_PIXELS, PixelBudget};
use crate::{Archive, Bitmap, Pixel, SkinDefect, SkinError};

/// A modern skin: one decoded background plus any static `<Image>` elements,
/// with any scripts ignored.
#[derive(Debug, Clone)]
pub struct ModernSkin {
    /// Static `<Image>` elements, keyed by normalized lowercase path.
    pub images: BTreeMap<String, Bitmap>,
    /// The decoded background image.
    pub background: Option<Bitmap>,
    /// Whether any script content was found and skipped.
    pub scripts_ignored: bool,
    /// Non-fatal defects recorded during assembly.
    pub defects: Vec<SkinDefect>,
}

impl ModernSkin {
    /// Look up a static image by name (case-insensitive).
    pub fn image(&self, name: &str) -> Option<&Bitmap> {
        self.images.get(&name.to_ascii_lowercase())
    }

    /// The decoded background image, if any.
    pub fn background(&self) -> Option<&Bitmap> {
        self.background.as_ref()
    }

    /// Whether scripts were found and ignored.
    pub fn scripts_ignored(&self) -> bool {
        self.scripts_ignored
    }

    /// Defects recorded during assembly.
    pub fn defects(&self) -> &[SkinDefect] {
        &self.defects
    }
}

/// Assemble a modern skin from an already-open archive.
///
/// Returns [`SkinError::Unsupported`] when the skin declares no usable
/// background — the skin is then unusable and the caller keeps the current
/// one. Defects accumulated along the way are attached to the returned
/// [`ModernSkin`].
///
/// # Errors
///
/// [`SkinError::Xml`] for an unreadable or malformed `skin.xml` or window
/// XML, [`SkinError::Unsupported`] for a missing window or no usable
/// background.
pub fn assemble_modern(archive: &Archive) -> Result<ModernSkin, SkinError> {
    assemble_modern_bounded(archive, MAX_SKIN_PIXELS)
}

/// Assembles a modern skin with a budget of at most `max_pixels` decoded
/// pixels.
///
/// The images of a skin are kept in memory as decoded pixels for as long as
/// the skin is loaded, so they are budgeted: an image that does not fit into
/// the budget is refused, and a skin whose images together need more than
/// the budget is rejected.
///
/// # Errors
///
/// [`SkinError::Xml`] for an unreadable or malformed `skin.xml` or window
/// XML, [`SkinError::Unsupported`] for a missing window or no usable
/// background, [`SkinError::TooManyPixels`] when the images need more
/// pixels than the budget allows.
pub fn assemble_modern_bounded(
    archive: &Archive,
    max_pixels: u64,
) -> Result<ModernSkin, SkinError> {
    let mut defects = Vec::new();
    let mut scripts_ignored = false;
    let mut script_source: Option<String> = None;

    let xml_bytes = archive
        .get("skin.xml")
        .ok_or_else(|| SkinError::Xml("skin.xml is missing".to_string()))?;
    let xml_text = std::str::from_utf8(xml_bytes)
        .map_err(|error| SkinError::Xml(format!("skin.xml is not UTF-8: {error}")))?;
    let skin_doc =
        Document::parse(xml_text).map_err(|error| SkinError::Xml(format!("skin.xml: {error}")))?;
    let root = skin_doc.root_element();
    if root.tag_name().name() != "Skin" {
        return Err(SkinError::Xml(format!(
            "root element is <{}>, expected <Skin>",
            root.tag_name().name()
        )));
    }

    let window_path = scan_skin_xml(root, &mut defects, &mut scripts_ignored, &mut script_source)?;

    for name in archive.names() {
        if name.to_ascii_lowercase().ends_with(".m") {
            scripts_ignored = true;
            script_source.get_or_insert(name.to_string());
        }
    }

    let window_name = resolve_path(&window_path).ok_or_else(|| {
        SkinError::Unsupported(format!("window path `{window_path}` is not allowed"))
    })?;
    let window_bytes = archive.get(&window_name).ok_or_else(|| {
        SkinError::Unsupported(format!(
            "window `{window_name}` is missing from the archive"
        ))
    })?;
    let window_text = std::str::from_utf8(window_bytes)
        .map_err(|error| SkinError::Xml(format!("{window_name} is not UTF-8: {error}")))?;
    let window_doc = Document::parse(window_text)
        .map_err(|error| SkinError::Xml(format!("{window_name}: {error}")))?;
    let window_root = window_doc.root_element();

    let (background_path, image_paths) = scan_window_xml(
        window_root,
        &window_name,
        &mut defects,
        &mut scripts_ignored,
        &mut script_source,
    );

    let mut background = None;
    let mut budget = PixelBudget::new(max_pixels);
    if let Some(path) = background_path
        && let Some((_, bitmap)) = load_image(archive, &path, &mut defects, &mut budget)?
    {
        background = Some(bitmap);
    }

    let mut images = BTreeMap::new();
    for path in image_paths {
        if let Some((resolved, bitmap)) = load_image(archive, &path, &mut defects, &mut budget)? {
            images.insert(resolved, bitmap);
        }
    }

    if scripts_ignored {
        let source = script_source.unwrap_or_else(|| "skin.xml".to_string());
        defects.push(SkinDefect::new(source, "scripts ignored (static subset)"));
    }

    if background.is_none() {
        return Err(SkinError::Unsupported(
            "modern skin has no usable background".to_string(),
        ));
    }

    Ok(ModernSkin {
        images,
        background,
        scripts_ignored,
        defects,
    })
}

/// Walk the `skin.xml` root element, recording script sightings and unknown
/// elements, and return the path of the first `<Window>`.
fn scan_skin_xml(
    root: roxmltree::Node<'_, '_>,
    defects: &mut Vec<SkinDefect>,
    scripts_ignored: &mut bool,
    script_source: &mut Option<String>,
) -> Result<String, SkinError> {
    for element in root.descendants() {
        let tag = element.tag_name().name();
        match tag {
            "Skin" | "Windows" | "Window" => {}
            "Script" | "Scripts" => {
                *scripts_ignored = true;
                script_source.get_or_insert("skin.xml".to_string());
            }
            _ => defects.push(SkinDefect::new(
                "skin.xml",
                format!("unsupported modern element `{tag}`"),
            )),
        }
    }

    root.descendants()
        .find(|element| element.tag_name().name() == "Window")
        .and_then(|element| {
            element
                .attribute("file")
                .or_else(|| element.attribute("href"))
                .map(str::to_string)
        })
        .ok_or_else(|| SkinError::Unsupported("modern skin declares no <Window>".to_string()))
}

/// Walk a window XML root element, returning the first `<Background>` path
/// and every `<Image>` path. Unknown elements become defects; scripts are
/// recorded and ignored.
fn scan_window_xml(
    root: roxmltree::Node<'_, '_>,
    window_name: &str,
    defects: &mut Vec<SkinDefect>,
    scripts_ignored: &mut bool,
    script_source: &mut Option<String>,
) -> (Option<String>, Vec<String>) {
    let mut background_path: Option<String> = None;
    let mut image_paths = Vec::new();
    for element in root.descendants() {
        let tag = element.tag_name().name();
        match tag {
            "Background" => {
                if background_path.is_none() {
                    background_path = element
                        .attribute("image")
                        .or_else(|| element.attribute("file"))
                        .or_else(|| element.attribute("href"))
                        .map(str::to_string);
                }
            }
            "Image" => {
                if let Some(path) = element
                    .attribute("image")
                    .or_else(|| element.attribute("file"))
                    .or_else(|| element.attribute("href"))
                {
                    image_paths.push(path.to_string());
                }
            }
            "Script" | "Scripts" => {
                *scripts_ignored = true;
                script_source.get_or_insert(window_name.to_string());
            }
            "Window" | "Skin" => {}
            _ => defects.push(SkinDefect::new(
                window_name,
                format!("unsupported modern element `{tag}`"),
            )),
        }
    }
    (background_path, image_paths)
}

/// Load one image from the archive: resolve, decode, and record defects.
///
/// Returns the normalized path (lowercase) and the decoded bitmap on
/// success, `None` otherwise. An image that needs more pixels than the
/// budget allows is not a defect but a refusal: the whole skin is rejected.
fn load_image(
    archive: &Archive,
    path: &str,
    defects: &mut Vec<SkinDefect>,
    budget: &mut PixelBudget,
) -> Result<Option<(String, Bitmap)>, SkinError> {
    let Some(resolved) = resolve_path(path) else {
        defects.push(SkinDefect::new(path, "image path is not allowed"));
        return Ok(None);
    };
    let Some(bytes) = archive.get(&resolved) else {
        defects.push(SkinDefect::new(path, "image is missing from the archive"));
        return Ok(None);
    };
    match decode_image(bytes, budget) {
        Ok(bitmap) => Ok(Some((resolved.to_ascii_lowercase(), bitmap))),
        Err(error @ SkinError::TooManyPixels { .. }) => Err(error),
        Err(error) => {
            defects.push(SkinDefect::new(
                path,
                format!("image could not be decoded: {error}"),
            ));
            Ok(None)
        }
    }
}
/// Decode an image by magic bytes: BMP or PNG.
///
/// The image is measured against `budget` before its pixels are allocated
/// and charged against it once it has been decoded.
fn decode_image(bytes: &[u8], budget: &mut PixelBudget) -> Result<Bitmap, SkinError> {
    if bytes.starts_with(b"BM") {
        let pixels = Bitmap::bmp_pixel_count(bytes)?;
        if !budget.allows(pixels) {
            return Err(budget.too_many(pixels));
        }
        let bitmap = Bitmap::decode_bmp(bytes)?;
        budget.charge(pixels);
        Ok(bitmap)
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        decode_png(bytes, budget)
    } else {
        Err(SkinError::Bmp(
            "unrecognized image format (expected BMP or PNG)".to_string(),
        ))
    }
}

/// Decode a PNG using the `png` crate with the `EXPAND` transformation, so
/// only 8-bit RGB or RGBA pixels reach the bitmap.
fn decode_png(bytes: &[u8], budget: &mut PixelBudget) -> Result<Bitmap, SkinError> {
    let cursor = std::io::Cursor::new(bytes);
    let mut decoder = png::Decoder::new(cursor);
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder
        .read_info()
        .map_err(|error| SkinError::Bmp(format!("PNG: {error}")))?;
    // The dimensions come from the file. They are checked before the pixel
    // buffer is allocated, so a header that announces a huge image cannot
    // make the process ask for gigabytes of memory.
    let (width, height) = (reader.info().width, reader.info().height);
    if width > MAX_DIMENSION || height > MAX_DIMENSION {
        return Err(SkinError::Bmp(format!(
            "PNG: dimension {width}x{height} exceeds {MAX_DIMENSION}x{MAX_DIMENSION}"
        )));
    }
    // The image is measured against the budget before the pixel buffer is
    // allocated.
    let pixels = u64::from(width) * u64::from(height);
    if !budget.allows(pixels) {
        return Err(budget.too_many(pixels));
    }
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| SkinError::Bmp("PNG: unsupported output format".to_string()))?;
    let mut buffer = vec![0u8; size];
    let info = reader
        .next_frame(&mut buffer)
        .map_err(|error| SkinError::Bmp(format!("PNG: {error}")))?;
    budget.charge(pixels);
    let mut pixels = Vec::new();
    let raw = &buffer[..info.buffer_size()];
    match info.color_type {
        png::ColorType::Rgb => {
            for chunk in raw.as_chunks::<3>().0 {
                pixels.push(Pixel {
                    r: chunk[0],
                    g: chunk[1],
                    b: chunk[2],
                    a: 255,
                });
            }
        }
        png::ColorType::Rgba => {
            for chunk in raw.as_chunks::<4>().0 {
                pixels.push(Pixel {
                    r: chunk[0],
                    g: chunk[1],
                    b: chunk[2],
                    a: chunk[3],
                });
            }
        }
        other => {
            return Err(SkinError::Bmp(format!(
                "unsupported PNG color type {other:?}"
            )));
        }
    }
    Bitmap::new(info.width, info.height, pixels)
}

/// Resolve a skin-relative path against the archive.
///
/// Rejects absolute paths and any `..` component; normalizes backslashes,
/// empty segments, and `.` segments. Returns `None` for an unusable path.
fn resolve_path(path: &str) -> Option<String> {
    let normalized = path.replace('\\', "/");
    if normalized.starts_with('/') {
        return None;
    }
    let mut components = Vec::new();
    for component in normalized.split('/') {
        match component {
            "" | "." => {}
            ".." => return None,
            _ => components.push(component),
        }
    }
    if components.is_empty() {
        return None;
    }
    Some(components.join("/"))
}
